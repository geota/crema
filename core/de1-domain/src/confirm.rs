//! How much a shell must ask before an action runs (#602).
//!
//! The core decides the gate; the shells only render it. [`confirm_gate`] is
//! the table: every action that is destructive, typed or undoable has a
//! [`ConfirmAction`], and its [`ConfirmGate`] says the level, whether the
//! confirm shows as destructive, and how a typed word matches. Each shell has
//! one confirm adapter that takes a [`ConfirmAction`] and reads its gate here,
//! so no call site picks its own (#680). [`confirm_text`] is the table of the
//! words around the gate (title, body, button). The restore plan
//! carries its level in [`RestorePlan::confirm`](crate::RestorePlan::confirm),
//! from the gate table.

use de1_protocol::CalTarget;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::calibration_confirm_word;
use crate::descale_boiler::{DESCALE_MAX_STEAM_C, DescaleBoiler};
use crate::units::celsius_to_fahrenheit;

/// The word a Replace restore asks the user to type: it wipes this device's
/// library and history.
pub const REPLACE_TYPED_WORD: &str = "ERASE";

/// The gate an action needs before it runs.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum ConfirmLevel {
    /// Runs at once.
    None,
    /// Runs at once, and the shell offers an Undo.
    Undo,
    /// A yes in a dialog.
    Ask,
    /// A danger dialog whose confirm stays disabled until the user types this
    /// word.
    Typed(String),
}

/// The word Erase all data asks the user to type: it wipes the device.
pub const ERASE_ALL_TYPED_WORD: &str = "ERASE";

/// The word a firmware update asks the user to type before it flashes.
pub const FIRMWARE_UPDATE_TYPED_WORD: &str = "UPDATE";

/// An action with a gate of its own: destructive, typed or undoable. A plain
/// question (rate this bag, apply these settings) isn't one; the shells ask
/// it without a gate.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum ConfirmAction {
    /// Settings › Erase all data (web: Reset app).
    EraseAll,
    /// A restore that replaces this device's library and history.
    RestoreReplace,
    /// A restore that merges into this device, when its plan asks.
    RestoreMerge,
    /// Reset the DE1's machine settings to factory defaults.
    ResetMachineSettings,
    /// Start with an empty history after the stored one couldn't open.
    StartEmptyHistory,
    /// Put Crema's own settings back to their defaults; the library and
    /// history stay.
    ResetPreferences,
    DeleteBag,
    DeleteRoaster,
    DeleteShot,
    DeleteProfile,
    /// Hide a built-in profile: nothing is lost, and Undo brings it back.
    HideBuiltinProfile,
    DeleteRecipe,
    DeleteBrewMethod,
    RemoveGrinder,
    /// Delete the shots older than a day.
    FreeUpSpace,
    /// Delete raw Bluetooth captures past the kept limit.
    DeleteCaptures,
    /// Keep fewer automatic Google Drive copies, deleting the older ones.
    DeleteDriveCopies,
    /// Leave an editor with unsaved changes.
    DiscardChanges,
    /// Disconnect the DE1 while it pours, so Crema's stops won't run.
    DisconnectWhilePouring,
    /// Forget a remembered DE1 or scale.
    ForgetDevice,
    /// Forget a paired remote, on the hub.
    ForgetRelayRemote,
    /// Forget the hub, on a remote.
    ForgetRelayHub,
    /// Make a new relay key, unpairing every device.
    ResetRelayKey,
    /// Start a descale, clean or steam-rinse cycle.
    StartMaintenance,
    /// Flash new DE1 firmware.
    FirmwareUpdate,
    /// Set the heater's mains voltage to this many volts: typed back.
    SetMainsVoltage(u16),
    /// Set the AC mains frequency to this many Hz: typed back.
    SetMainsFrequency(u16),
    /// Write a sensor calibration.
    CalibrateSensor(CalTarget),
    /// Put a sensor's calibration back to its factory value.
    ResetSensorCalibration(CalTarget),
    /// Set the machine-wide flow multiplier.
    SetFlowDefault,
    /// Put the machine-wide flow multiplier back to its default.
    ResetFlowDefault,
}

/// What an action's confirm needs: the gate, whether it shows as
/// destructive, and how a typed word matches.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmGate {
    pub level: ConfirmLevel,
    /// The confirm button shows as destructive.
    pub danger: bool,
    /// A [`ConfirmLevel::Typed`] word matches in any case. Always false for
    /// the other levels.
    pub ignore_case: bool,
}

impl ConfirmGate {
    const fn ask(danger: bool) -> Self {
        Self {
            level: ConfirmLevel::Ask,
            danger,
            ignore_case: false,
        }
    }

    fn typed(word: impl Into<String>, danger: bool, ignore_case: bool) -> Self {
        Self {
            level: ConfirmLevel::Typed(word.into()),
            danger,
            ignore_case,
        }
    }
}

/// The gate `action` needs (#602), as both shells show it today.
///
/// A typed word that guards data (ERASE) is exact and destructive. A word
/// typed as a deliberate input (UPDATE, a sensor's name, "flow") matches in
/// any case. A mains value is typed back exactly; the voltage is
/// destructive (a wrong one can damage the heater), the frequency isn't.
#[must_use]
pub fn confirm_gate(action: &ConfirmAction) -> ConfirmGate {
    use ConfirmAction as A;
    match action {
        A::EraseAll => ConfirmGate::typed(ERASE_ALL_TYPED_WORD, true, false),
        A::RestoreReplace => ConfirmGate::typed(REPLACE_TYPED_WORD, true, false),
        // Discarding edits loses nothing saved: a plain yes (owner, #602).
        // Resetting preferences keeps every bag, profile and shot (X44).
        A::RestoreMerge
        | A::ForgetDevice
        | A::StartMaintenance
        | A::DiscardChanges
        | A::ResetPreferences => ConfirmGate::ask(false),
        A::ResetMachineSettings
        | A::StartEmptyHistory
        | A::DeleteBag
        | A::DeleteRoaster
        | A::DeleteShot
        | A::DeleteProfile
        | A::DeleteRecipe
        | A::DeleteBrewMethod
        | A::RemoveGrinder
        | A::FreeUpSpace
        | A::DeleteCaptures
        | A::DeleteDriveCopies
        | A::DisconnectWhilePouring
        | A::ForgetRelayRemote
        | A::ForgetRelayHub
        | A::ResetRelayKey => ConfirmGate::ask(true),
        A::HideBuiltinProfile => ConfirmGate {
            level: ConfirmLevel::Undo,
            danger: false,
            ignore_case: false,
        },
        A::FirmwareUpdate => ConfirmGate::typed(FIRMWARE_UPDATE_TYPED_WORD, false, true),
        // A wrong voltage can damage the heater: destructive. A wrong
        // frequency only skews shot volumes: typed back, not destructive
        // (owner, #602).
        A::SetMainsVoltage(v) => ConfirmGate::typed(v.to_string(), true, false),
        A::SetMainsFrequency(v) => ConfirmGate::typed(v.to_string(), false, false),
        A::CalibrateSensor(t) => ConfirmGate::typed(calibration_confirm_word(*t), false, true),
        A::ResetSensorCalibration(t) => {
            ConfirmGate::typed(calibration_confirm_word(*t), true, true)
        }
        A::SetFlowDefault => {
            ConfirmGate::typed(calibration_confirm_word(CalTarget::Flow), false, true)
        }
        A::ResetFlowDefault => {
            ConfirmGate::typed(calibration_confirm_word(CalTarget::Flow), true, true)
        }
    }
}

/// [`confirm_gate`] over JSON: a [`ConfirmAction`] in, its [`ConfirmGate`]
/// out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn confirm_gate_json(input_json: &str) -> Result<String, String> {
    let action: ConfirmAction = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&confirm_gate(&action)).map_err(|e| e.to_string())
}

/// The maintenance cycles that ask before they start, besides the descale
/// ([`ConfirmQuestion::StartDescale`]).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MaintenanceCycle {
    Clean,
    SteamRinse,
}

/// What a confirm asks about, with the values its words name. Dates and
/// sizes arrive as the shell shows them. The restore, discard and forget
/// questions have their own words: the restore plan, [`discard_changes_text`]
/// and [`forget_device_text`].
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum ConfirmQuestion {
    EraseAll,
    ResetPreferences,
    ResetMachineSettings,
    StartEmptyHistory,
    DisconnectWhilePouring,
    /// A shot, by its profile (or method) and when it was pulled.
    #[serde(rename_all = "camelCase")]
    DeleteShot {
        name: String,
        pulled: Option<String>,
        pinned: bool,
        on_visualizer: bool,
    },
    #[serde(rename_all = "camelCase")]
    DeleteBag {
        name: String,
        on_visualizer: bool,
    },
    /// A roaster with `bags` filed under it, kept or deleted too.
    #[serde(rename_all = "camelCase")]
    DeleteRoaster {
        name: String,
        bags: u32,
        delete_bags: bool,
        on_visualizer: bool,
    },
    /// A custom profile that `bags` prefer: they lose the link.
    #[serde(rename_all = "camelCase")]
    DeleteProfile {
        name: String,
        bags: u32,
    },
    DeleteRecipe(String),
    /// A custom brew method; its `recipes` stay.
    #[serde(rename_all = "camelCase")]
    DeleteBrewMethod {
        name: String,
        recipes: u32,
    },
    RemoveGrinder(String),
    /// Delete the shots dated before a day.
    #[serde(rename_all = "camelCase")]
    FreeUpSpace {
        shots: u32,
        before: String,
        size: String,
        pinned_kept: u32,
        back_up: bool,
    },
    /// Delete this many raw captures.
    DeleteCaptures(u32),
    /// Keep `keep` automatic Drive copies. `doomed` is how many today's
    /// listing puts past that, `None` when Drive couldn't be listed. The next
    /// backup adds a copy, which can push one more out, so it's "at least".
    #[serde(rename_all = "camelCase")]
    DeleteDriveCopies {
        keep: u32,
        doomed: Option<u32>,
    },
    /// Forget a paired remote, on the hub.
    ForgetRelayRemote(String),
    /// Forget the hub, on a remote.
    ForgetRelayHub(String),
    ResetRelayKey,
    StartMaintenance(MaintenanceCycle),
    /// Start a descale, with the steam boiler as the core last said
    /// (`Event::DescaleBoilerChanged`). Too hot only advises, as in Decenza.
    #[serde(rename_all = "camelCase")]
    StartDescale {
        boiler: DescaleBoiler,
        /// Temperatures show in °F.
        fahrenheit: bool,
    },
    FirmwareUpdate,
    SetMainsVoltage(u16),
    SetMainsFrequency(u16),
    CalibrateSensor(CalTarget),
    ResetSensorCalibration(CalTarget),
    /// The new machine-wide flow multiplier, as shown ("1.05").
    SetFlowDefault(String),
    ResetFlowDefault,
}

/// A confirm's words.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmText {
    pub title: String,
    /// Empty for the firmware update, whose step shows the builds instead.
    pub body: String,
    pub confirm_label: String,
}

/// What to wait for before a descale, or `None` with the boiler cool enough.
/// The limit and the reason are Decenza's (`DescalingPage.qml`).
fn descale_wait(boiler: DescaleBoiler, fahrenheit: bool) -> Option<String> {
    let limit = if fahrenheit {
        format!("{:.0} °F", celsius_to_fahrenheit(DESCALE_MAX_STEAM_C))
    } else {
        format!("{DESCALE_MAX_STEAM_C:.0} °C")
    };
    let until = format!("ait until it is below {limit}");
    let from_hot = "which can take an hour and a half from hot";
    let wait = match boiler {
        DescaleBoiler::Cool => return None,
        DescaleBoiler::Unknown => {
            format!("The steam boiler’s temperature isn’t known yet. W{until}.")
        }
        DescaleBoiler::HeaterOn => format!(
            "The steam boiler is hot and its heater is on. Turn steam off or put the DE1 to sleep, then w{until}, {from_hot}."
        ),
        DescaleBoiler::Cooling { minutes_left: None } => {
            format!("The steam boiler is still hot. W{until}, {from_hot}.")
        }
        DescaleBoiler::Cooling {
            minutes_left: Some(minutes),
        } => format!("The steam boiler is still hot. W{until}, in about {minutes} min."),
    };
    Some(format!("{wait} Descaling it hot can damage the machine."))
}

const UNDONE: &str = "This can’t be undone.";

/// `n` with its thousands grouped: "1,234".
fn grouped(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "1 bag" / "2 bags".
fn count(n: u32, one: &str) -> String {
    format!("{} {one}{}", grouped(n), if n == 1 { "" } else { "s" })
}

const fn from_where(on_visualizer: bool) -> &'static str {
    if on_visualizer {
        "from this device and from Visualizer"
    } else {
        "from this device"
    }
}

/// The words of `question` (X44), one source for both shells.
///
/// Every title is a question: verb + kind of object + "?". Every body names
/// the object ("X" in curly quotes; a shot also by date and time) and says
/// "This can't be undone." only when that is true. No body repeats a typed
/// word: the field says it. A shell may add a sentence about its own
/// platform after the body.
#[must_use]
#[allow(clippy::too_many_lines)] // one arm per question
pub fn confirm_text(question: &ConfirmQuestion) -> ConfirmText {
    use ConfirmQuestion as Q;
    let text = |title: &str, body: &str, confirm_label: &str| ConfirmText {
        title: title.to_owned(),
        body: body.to_owned(),
        confirm_label: confirm_label.to_owned(),
    };
    match question {
        Q::EraseAll => text(
            "Erase all data on this device?",
            &format!(
                "Every bag, roaster, shot, recipe and custom profile, bag photos, all preferences, \
                 your paired devices, Bluetooth captures, and your Visualizer, Decent and Google \
                 Drive sign-ins are deleted from this device. Built-in profiles, backups you saved, \
                 and your DE1’s own settings stay. {UNDONE}"
            ),
            "Erase everything",
        ),
        Q::ResetPreferences => text(
            "Reset preferences?",
            "Crema’s settings go back to their defaults. Your bags, profiles and shots are kept.",
            "Reset",
        ),
        Q::ResetMachineSettings => text(
            "Reset machine settings?",
            "The 7 DE1 machine settings go back to factory defaults. Your flow calibration stays.",
            "Reset",
        ),
        Q::StartEmptyHistory => text(
            "Start an empty history?",
            "The old copy and any backups stay where they are.",
            "Start empty",
        ),
        Q::DisconnectWhilePouring => text(
            "Disconnect while pouring?",
            "The machine is pouring. If you disconnect, Crema’s stops won’t run.",
            "Disconnect",
        ),
        Q::DeleteShot {
            name,
            pulled,
            pinned,
            on_visualizer,
        } => {
            let from = pulled
                .as_ref()
                .map(|p| format!(" from {p}"))
                .unwrap_or_default();
            let pin = if *pinned { "It’s pinned. " } else { "" };
            text(
                "Delete shot?",
                &format!(
                    "“{name}”{from} will be removed {}. {pin}{UNDONE}",
                    from_where(*on_visualizer)
                ),
                "Delete",
            )
        }
        Q::DeleteBag {
            name,
            on_visualizer,
        } => text(
            "Delete bag?",
            &format!(
                "“{name}” will be removed {}. {UNDONE}",
                from_where(*on_visualizer)
            ),
            "Delete",
        ),
        Q::DeleteRoaster {
            name,
            bags,
            delete_bags,
            on_visualizer,
        } => {
            let filed = count(*bags, "bag");
            let place = from_where(*on_visualizer);
            match (*bags, *delete_bags) {
                (0, _) => text(
                    "Delete roaster?",
                    &format!("“{name}” will be removed {place}. {UNDONE}"),
                    "Delete",
                ),
                (_, true) => text(
                    "Delete roaster?",
                    &format!("“{name}” and its {filed} will be removed {place}. {UNDONE}"),
                    &format!("Delete roaster and {filed}"),
                ),
                (_, false) => text(
                    "Delete roaster?",
                    &format!(
                        "“{name}” will be removed. Its {filed} stay in your library, with no roaster."
                    ),
                    "Delete",
                ),
            }
        }
        Q::DeleteProfile { name, bags } => {
            let links = match bags {
                0 => String::new(),
                1 => " 1 bag prefers it; that link will be cleared.".to_owned(),
                n => format!(
                    " {} bags prefer it; their links will be cleared.",
                    grouped(*n)
                ),
            };
            text(
                "Delete profile?",
                &format!("“{name}” will be removed.{links} {UNDONE}"),
                "Delete",
            )
        }
        Q::DeleteRecipe(name) => text(
            "Delete recipe?",
            &format!("“{name}” will be removed. {UNDONE}"),
            "Delete",
        ),
        Q::DeleteBrewMethod { name, recipes } => {
            let kept = match recipes {
                0 => String::new(),
                1 => " Your recipe for it stays and still runs.".to_owned(),
                n => format!(" Your {} recipes for it stay and still run.", grouped(*n)),
            };
            text(
                "Delete brew method?",
                &format!("“{name}” leaves the method pickers. Past brews keep the name.{kept}"),
                "Delete",
            )
        }
        Q::RemoveGrinder(name) => text(
            "Remove grinder?",
            &format!(
                "“{name}” leaves Devices and the pickers. Shots and bags keep it, and you can restore it from Archived."
            ),
            "Remove",
        ),
        Q::FreeUpSpace {
            shots,
            before,
            size,
            pinned_kept,
            back_up,
        } => {
            let kept = match pinned_kept {
                0 => String::new(),
                1 => " 1 pinned shot older than that stays.".to_owned(),
                n => format!(" {} pinned shots older than that stay.", grouped(*n)),
            };
            let n = count(*shots, "shot");
            text(
                "Free up space?",
                &format!(
                    "Delete {n} older than {before} from this device, about {size}?{kept} Copies on Visualizer stay there and won’t come back with a sync. Bag weights don’t change. {UNDONE}"
                ),
                &if *back_up {
                    format!("Back up, then delete {}", grouped(*shots))
                } else {
                    format!("Delete {n}")
                },
            )
        }
        Q::DeleteCaptures(n) => text(
            &format!("Delete {}?", count(*n, "raw capture")),
            &format!(
                "This deletes the raw captures of {} now. They can’t be rebuilt; the shots and their curves stay. Pinned shots keep theirs.",
                count(*n, "older shot")
            ),
            "Delete captures",
        ),
        Q::DeleteDriveCopies { keep, doomed } => {
            let copies = |n: u32| if n == 1 { "copy" } else { "copies" };
            let (body, label) = match doomed {
                None => (
                    format!(
                        "Older automatic copies past {keep} are deleted at the next backup. Drive couldn't be listed to count them."
                    ),
                    "Delete older copies".to_owned(),
                ),
                Some(0) => (
                    format!(
                        "Later backups keep {keep}; the next one may delete the oldest automatic copy. Deleted copies go to Drive's trash, where they stay 30 days."
                    ),
                    format!("Keep {keep}"),
                ),
                Some(n) => (
                    format!(
                        "The next backup deletes at least {n} older automatic {} from Drive. They go to Drive's trash, where they stay 30 days.",
                        copies(*n)
                    ),
                    format!("Delete {n} {}", copies(*n)),
                ),
            };
            text(
                &format!("Keep {keep} automatic {}?", copies(*keep)),
                &body,
                &label,
            )
        }
        Q::ForgetRelayRemote(name) => text(
            "Forget remote?",
            &format!("“{name}” is disconnected now and has to pair again."),
            "Forget",
        ),
        Q::ForgetRelayHub(name) => text(
            "Forget hub?",
            &format!("This device stops connecting through “{name}” until you pair again."),
            "Forget",
        ),
        Q::ResetRelayKey => text(
            "Reset pairing key?",
            "Every paired device has to pair with this one again.",
            "Reset",
        ),
        Q::StartDescale { boiler, fahrenheit } => {
            let wait = descale_wait(*boiler, *fahrenheit).map_or_else(String::new, |w| w + "\n\n");
            let hot = matches!(
                boiler,
                DescaleBoiler::HeaterOn | DescaleBoiler::Cooling { .. }
            );
            text(
                "Start the descale cycle?",
                &format!(
                    "{wait}Have descaling solution in the tank and a container under the group. It takes about 15 minutes."
                ),
                if hot { "Descale anyway" } else { "Start" },
            )
        }
        Q::StartMaintenance(MaintenanceCycle::Clean) => text(
            "Start the cleaning cycle?",
            "Fit the blind basket with a cleaning tablet. It pumps water through at high pressure.",
            "Start",
        ),
        Q::StartMaintenance(MaintenanceCycle::SteamRinse) => text(
            "Start a steam rinse?",
            "Clears the steam line. Keep the wand over the drip tray.",
            "Start",
        ),
        Q::FirmwareUpdate => text("Update the DE1 firmware?", "", "Start update"),
        Q::SetMainsVoltage(v) => text(
            &format!("Set mains voltage to {v} V?"),
            "Wrong voltage on your mains can permanently damage your heater. Check your wall outlet matches before you go on.",
            &format!("Set {v} V"),
        ),
        Q::SetMainsFrequency(hz) => text(
            &format!("Set mains frequency to {hz} Hz?"),
            "Wrong AC frequency mis-calibrates the volume integrator (no hardware damage, but shot volumes drift up to 5 %). Check your mains frequency.",
            &format!("Set {hz} Hz"),
        ),
        Q::CalibrateSensor(target) => {
            let sensor = calibration_confirm_word(*target);
            text(
                &format!("Calibrate the {sensor} sensor?"),
                &format!(
                    "Calibration changes how the DE1 reads {sensor} from now on. Enter what the DE1 showed and what your reference measured."
                ),
                "Apply",
            )
        }
        Q::ResetSensorCalibration(target) => {
            let sensor = calibration_confirm_word(*target);
            text(
                &format!("Reset the {sensor} calibration?"),
                &format!("The DE1 goes back to its factory reading for {sensor}."),
                "Reset",
            )
        }
        Q::SetFlowDefault(multiplier) => text(
            "Set the machine default?",
            &format!(
                "Profiles without their own value pour at this multiplier (×{multiplier}). Calibrate only against a known reference."
            ),
            &format!("Apply ×{multiplier}"),
        ),
        Q::ResetFlowDefault => text(
            "Reset the machine default?",
            "Profiles without their own value go back to ×1.00.",
            "Reset",
        ),
    }
}

/// [`confirm_text`] over JSON: a [`ConfirmQuestion`] in, its [`ConfirmText`]
/// out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn confirm_text_json(input_json: &str) -> Result<String, String> {
    let question: ConfirmQuestion = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&confirm_text(&question)).map_err(|e| e.to_string())
}

/// The words for leaving a dirty editor, independent of the gate or shell.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardChangesText {
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    pub cancel_label: String,
}

/// The discard question every guarded editor shows (#602). The dismiss
/// reads "Keep editing" so it can't be taken for the editor's own Cancel
/// (X44).
#[must_use]
pub fn discard_changes_text() -> DiscardChangesText {
    DiscardChangesText {
        title: "Discard unsaved changes?".to_owned(),
        body: "Your edits haven’t been saved.".to_owned(),
        confirm_label: "Discard".to_owned(),
        cancel_label: "Keep editing".to_owned(),
    }
}

/// [`discard_changes_text`] over JSON: null in, the four labels out.
///
/// # Errors
/// On malformed input.
pub fn discard_changes_text_json(input_json: &str) -> Result<String, String> {
    serde_json::from_str::<()>(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&discard_changes_text()).map_err(|e| e.to_string())
}

/// Which remembered device a Forget is for.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ForgetKind {
    De1,
    Scale,
}

/// The Forget dialog both shells show (#618): one source for its words.
/// Each shell does its own platform step (web revokes the site's Bluetooth
/// permission, Android drops the "nearby" association) and may add a
/// sentence saying so.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgetDeviceText {
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    /// The gate: Forget always asks (it disconnects a live device).
    pub level: ConfirmLevel,
}

/// The Forget dialog for `kind`: it asks, then Crema disconnects the device
/// and stops reconnecting it.
#[must_use]
pub fn forget_device_text(kind: ForgetKind) -> ForgetDeviceText {
    let what = match kind {
        ForgetKind::De1 => "DE1",
        ForgetKind::Scale => "scale",
    };
    ForgetDeviceText {
        title: format!("Forget this {what}?"),
        body: "Crema disconnects it and stops reconnecting it. To use it again, connect it from the device list."
            .to_owned(),
        confirm_label: format!("Forget {what}"),
        level: confirm_gate(&ConfirmAction::ForgetDevice).level,
    }
}

/// [`forget_device_text`]'s input over JSON.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgetDeviceInput {
    pub kind: ForgetKind,
}

/// [`forget_device_text`] over JSON: a [`ForgetDeviceInput`] in, a
/// [`ForgetDeviceText`] out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn forget_device_text_json(input_json: &str) -> Result<String, String> {
    let input: ForgetDeviceInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&forget_device_text(input.kind)).map_err(|e| e.to_string())
}

/// Where a Replace restore's "Back up first" sends the backup: Google Drive
/// when it's connected, else a file.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackupDestination {
    Drive,
    File,
}

/// The "Back up first" choice's label for `to` (#680, X44): one source, so
/// the choice always says where the backup goes. It sits beside "Don't back
/// up" under a "Back up first" heading in the confirm.
#[must_use]
pub fn back_up_first_label(to: BackupDestination) -> &'static str {
    match to {
        BackupDestination::Drive => "To Drive",
        BackupDestination::File => "To a file",
    }
}

/// [`back_up_first_label`] over JSON: a [`BackupDestination`] in (`"drive"`
/// or `"file"`), the label out as a JSON string.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn back_up_first_label_json(input_json: &str) -> Result<String, String> {
    let to: BackupDestination = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(back_up_first_label(to)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(q: &ConfirmQuestion) -> String {
        confirm_text(q).body
    }

    /// Both shells send this shape and read `title`, `body`, `confirmLabel`.
    #[test]
    fn a_question_crosses_as_type_and_content() {
        let out: serde_json::Value = serde_json::from_str(
            &confirm_text_json(
                r#"{"type":"deleteShot","content":{"name":"Test Espresso","pulled":"Dec 6, 18:33","pinned":true,"onVisualizer":true}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            out,
            serde_json::json!({
                "title": "Delete shot?",
                "body": "“Test Espresso” from Dec 6, 18:33 will be removed from this device and from Visualizer. It’s pinned. This can’t be undone.",
                "confirmLabel": "Delete",
            })
        );
        // An absent time is left out of the sentence.
        assert!(
            confirm_text_json(r#"{"type":"deleteShot","content":{"name":"Shot","pinned":false,"onVisualizer":false}}"#)
                .unwrap()
                .contains("“Shot” will be removed from this device. This can’t be undone.")
        );
    }

    #[test]
    fn counts_are_grouped_and_agree_in_number() {
        assert_eq!(count(1, "bag"), "1 bag");
        assert_eq!(count(999, "bag"), "999 bags");
        assert_eq!(count(1_234_567, "bag"), "1,234,567 bags");
        let roaster = |bags, delete_bags| {
            confirm_text(&ConfirmQuestion::DeleteRoaster {
                name: "Test Roastery".into(),
                bags,
                delete_bags,
                on_visualizer: false,
            })
        };
        assert_eq!(
            roaster(1200, true).confirm_label,
            "Delete roaster and 1,200 bags"
        );
        assert_eq!(
            roaster(2, false).body,
            "“Test Roastery” will be removed. Its 2 bags stay in your library, with no roaster."
        );
        // No bags: the choice doesn't matter.
        assert_eq!(roaster(0, true), roaster(0, false));
    }

    #[test]
    fn a_profile_delete_says_how_many_bags_lose_it() {
        let q = |bags| ConfirmQuestion::DeleteProfile {
            name: "Blooming".into(),
            bags,
        };
        assert_eq!(
            body(&q(0)),
            "“Blooming” will be removed. This can’t be undone."
        );
        assert_eq!(
            body(&q(1)),
            "“Blooming” will be removed. 1 bag prefers it; that link will be cleared. This can’t be undone."
        );
        assert_eq!(
            body(&q(2)),
            "“Blooming” will be removed. 2 bags prefer it; their links will be cleared. This can’t be undone."
        );
    }

    #[test]
    fn free_up_space_follows_the_backup_choice() {
        let q = |back_up| {
            confirm_text(&ConfirmQuestion::FreeUpSpace {
                shots: 3,
                before: "Jan 1, 2026".into(),
                size: "3.0 MB".into(),
                pinned_kept: 1,
                back_up,
            })
        };
        assert_eq!(
            q(true).body,
            "Delete 3 shots older than Jan 1, 2026 from this device, about 3.0 MB? 1 pinned shot older than that stays. \
             Copies on Visualizer stay there and won’t come back with a sync. Bag weights don’t change. This can’t be undone."
        );
        assert_eq!(q(true).confirm_label, "Back up, then delete 3");
        assert_eq!(q(false).confirm_label, "Delete 3 shots");
    }

    /// A listing taken now can miss the copy the next backup adds.
    #[test]
    fn drive_copies_never_promise_an_exact_count() {
        let q = |doomed| confirm_text(&ConfirmQuestion::DeleteDriveCopies { keep: 3, doomed });
        assert!(q(Some(1)).body.contains("at least 1 older automatic copy "));
        assert_eq!(q(Some(2)).confirm_label, "Delete 2 copies");
        assert!(q(Some(0)).body.contains("may delete the oldest"));
        assert_eq!(q(Some(0)).confirm_label, "Keep 3");
        assert_eq!(q(None).confirm_label, "Delete older copies");
    }

    /// X44: every title is a question, and no body repeats the word its
    /// field asks for.
    #[test]
    fn a_typed_question_leaves_the_word_to_its_field() {
        use ConfirmAction as A;
        use ConfirmQuestion as Q;
        let pairs = [
            (A::EraseAll, Q::EraseAll),
            (A::FirmwareUpdate, Q::FirmwareUpdate),
            (A::SetMainsVoltage(230), Q::SetMainsVoltage(230)),
            (A::SetMainsFrequency(50), Q::SetMainsFrequency(50)),
            (
                A::CalibrateSensor(CalTarget::Pressure),
                Q::CalibrateSensor(CalTarget::Pressure),
            ),
            (A::SetFlowDefault, Q::SetFlowDefault("1.05".into())),
        ];
        for (action, question) in pairs {
            assert!(
                matches!(confirm_gate(&action).level, ConfirmLevel::Typed(_)),
                "{action:?}"
            );
            let text = confirm_text(&question);
            assert!(text.title.ends_with('?'), "{}", text.title);
            assert!(
                !text.body.contains("Type ") && !text.body.contains("type “"),
                "{}",
                text.body
            );
        }
    }

    #[test]
    fn back_up_first_says_where_it_goes() {
        assert_eq!(
            back_up_first_label_json("\"drive\"").unwrap(),
            "\"To Drive\""
        );
        assert_eq!(
            back_up_first_label_json("\"file\"").unwrap(),
            "\"To a file\""
        );
    }

    /// Over an editor the dismiss can't read "Cancel": the editor has its
    /// own Cancel just above the dialog (X44).
    #[test]
    fn discard_dismiss_reads_keep_editing() {
        let text = discard_changes_text();
        assert_eq!(text.cancel_label, "Keep editing");
        assert_eq!(text.confirm_label, "Discard");
        let json: serde_json::Value =
            serde_json::from_str(&discard_changes_text_json("null").unwrap()).unwrap();
        assert_eq!(json["cancelLabel"], "Keep editing");
    }

    /// Reset preferences keeps the library and history: a plain yes, not a
    /// destructive one (X44).
    #[test]
    fn reset_preferences_asks_without_danger() {
        let gate = confirm_gate(&ConfirmAction::ResetPreferences);
        assert_eq!(gate.level, ConfirmLevel::Ask);
        assert!(!gate.danger);
        assert_eq!(
            confirm_gate_json(r#"{"type":"resetPreferences"}"#).unwrap(),
            r#"{"level":{"type":"ask"},"danger":false,"ignoreCase":false}"#
        );
    }

    /// The shells match on this shape: `{"type":"typed","content":"ERASE"}`.
    #[test]
    fn a_level_crosses_as_type_and_content() {
        assert_eq!(
            serde_json::to_value(confirm_gate(&ConfirmAction::RestoreReplace).level).unwrap(),
            serde_json::json!({ "type": "typed", "content": "ERASE" })
        );
        assert_eq!(
            serde_json::to_value(ConfirmLevel::None).unwrap(),
            serde_json::json!({ "type": "none" })
        );
        assert_eq!(
            serde_json::to_value(ConfirmLevel::Ask).unwrap(),
            serde_json::json!({ "type": "ask" })
        );
    }

    /// The descale confirm says to wait only while the boiler isn't known to
    /// be cool, and never blocks the start.
    #[test]
    fn a_descale_says_to_wait_for_the_steam_boiler() {
        const USUAL: &str = "Have descaling solution in the tank and a container under the group. It takes about 15 minutes.";
        let ask = |boiler, fahrenheit| {
            confirm_text(&ConfirmQuestion::StartDescale { boiler, fahrenheit })
        };
        let cool = ask(DescaleBoiler::Cool, false);
        assert_eq!(cool.body, USUAL);
        assert_eq!(cool.confirm_label, "Start");

        let cooling = ask(
            DescaleBoiler::Cooling {
                minutes_left: Some(45),
            },
            false,
        );
        assert_eq!(
            cooling.body,
            format!(
                "The steam boiler is still hot. Wait until it is below 60 °C, in about 45 min. Descaling it hot can damage the machine.\n\n{USUAL}"
            )
        );
        assert_eq!(cooling.confirm_label, "Descale anyway");

        let unsettled = ask(DescaleBoiler::Cooling { minutes_left: None }, true);
        assert!(unsettled.body.contains("below 140 °F, which can take"));
        assert!(!unsettled.body.contains(" min."));

        let heated = ask(DescaleBoiler::HeaterOn, false);
        assert!(heated.body.contains("put the DE1 to sleep"));
        assert_eq!(heated.confirm_label, "Descale anyway");

        let unknown = ask(DescaleBoiler::Unknown, false);
        assert!(unknown.body.contains("isn’t known yet"));
        assert_eq!(unknown.confirm_label, "Start");
    }
}
