//! Relayed commands: the `control` frame's method and argument string for
//! each, and the argument checks a hub runs on whatever a remote sends.
//!
//! The wire form is byte for byte what the Android shell sent before this
//! moved into the core: `tests/golden/v4/control/` pins it, and the refusal
//! texts a remote shows are unchanged too (see [`crate::jvm`] for the Kotlin
//! number and text rules they keep).
//!
//! `machineState IDLE` is Stop alone; [`RelayCommand::Wake`] is its own verb,
//! `wake`, which a hub runs as the one-way wake (`CremaCore::request_wake`):
//! sent late, it never stops what the machine has begun since (#1301).
//!
//! A remote's Coffee, Steam and Hot water carry the time they were tapped,
//! on the hub's clock (X61): `startShot <ms>`, `machineState STEAM,<ms>` and
//! `machineState HOT_WATER,<ms>`. The hub refuses one that is late, or comes
//! while its recipe runs (`CremaCore::hub_relay_start_refusal`); one with no
//! time, from an older Crema, is refused here.
//!
//! [`RelayCommand::SetQc`] has no wire form (relay v4 R4: a remote doesn't
//! send the Quick Controls machine settings); it is here for its range check,
//! which the hub runs on its own edits.

use std::sync::LazyLock;

use de1_domain::{
    CupChanges, CupField, HOT_WATER_FIRMWARE, QuickControlBounds, ScaleRole, StepRange,
    grind_number, hot_water_bounds, profile_bounds::MAX_TEMPERATURE_C, quick_control_bounds,
};

use crate::jvm;

/// A command one device asks the device holding the machine to run.
#[derive(Debug, Clone, PartialEq)]
pub enum RelayCommand {
    /// Start a shot through the hub's start sequence.
    StartShot {
        /// When it was tapped, on the hub's clock (ms).
        tapped_ms: u64,
    },
    /// End whatever the machine is doing.
    Stop,
    /// Wake the machine if it is still asleep. Never stops anything.
    Wake,
    /// Put the machine to sleep.
    Sleep,
    /// Start steam.
    StartSteam {
        /// When it was tapped, on the hub's clock (ms).
        tapped_ms: u64,
    },
    /// Start hot water.
    StartHotWater {
        /// When it was tapped, on the hub's clock (ms).
        tapped_ms: u64,
    },
    /// Start a group flush.
    StartFlush,
    /// Start a steam rinse.
    StartSteamRinse,
    /// Start descaling.
    StartDescale,
    /// Start the cleaning cycle.
    StartClean,
    /// Cancel the maintenance cycle the hub is following.
    CancelMaintenance,
    /// Tare the scale.
    TareScale,
    /// Tare the hub's dose scale (#667): its core's `tare_dose_scale`, the
    /// same writes as its own Dose-card Tare.
    TareDoseScale,
    /// Pick the container on one of the hub's scales, or none (#677). The
    /// hub's core decides (`CremaCore::hub_pick_container`), and nothing is
    /// sent to the scale.
    PickContainer {
        /// The scale it is on.
        role: ScaleRole,
        /// One of the hub's containers; `None` for no container.
        id: Option<String>,
    },
    /// Select the active profile.
    SetActiveProfile {
        /// The profile id.
        id: String,
    },
    /// Pick one of the hub's recipes (recipes-unified §7.1): the hub arms it
    /// through its pick gate. It never starts the machine or a step.
    SetActiveRecipe {
        /// The recipe id, from the hub's menu.
        id: String,
    },
    /// A tap on the hub's recipe run (recipes-unified §7.1). The hub's core
    /// decodes and applies it (`CremaCore::hub_apply_relay_command`); no
    /// shell runs one.
    RecipeStep {
        /// The run and step shown when it was tapped, and when.
        tap: RecipeTap,
        /// What it asks of that step.
        action: RecipeStepAction,
    },
    /// End the hub's recipe run as partial, from the step shown.
    EndRecipe {
        /// The run and step shown when it was tapped, and when.
        tap: RecipeTap,
    },
    /// Set a Steam step of the hub's run for this cup (#1207), applied as a
    /// [`Self::RecipeStep`] is. Never the hub's own steam time, which is a
    /// machine setting ([`Self::SetQc`]).
    SetSteamStep {
        /// The run shown and its Steam step, and when it was tapped.
        tap: RecipeTap,
        /// The value; `None` goes back to the recipe's (↺).
        set: Option<SteamStepSet>,
    },
    /// Type the hand brew's dose of the hub's run for this cup (#1215),
    /// applied as a [`Self::RecipeStep`] is.
    SetBrewDose {
        /// The run and step shown, and when it was tapped.
        tap: RecipeTap,
        /// The dose; `None` goes back to the weighed one or the recipe's.
        set: Option<BrewDoseSet>,
    },
    /// Set the dose or yield of the hub's run's one Shot step for this cup
    /// (#1494), applied as a [`Self::RecipeStep`] is.
    SetShotStep {
        /// The run shown and its Shot step, and when it was tapped.
        tap: RecipeTap,
        /// What it sets.
        set: ShotStepSet,
    },
    /// Select the active bean, or none.
    SetActiveBean {
        /// The bean id; `None` for no bean.
        id: Option<String>,
    },
    /// Select the active grinder, or none. A pick carries the record's name.
    SetActiveGrinder {
        /// The grinder id; `None` for no grinder.
        id: Option<String>,
        /// The picked record's name.
        name: Option<String>,
    },
    /// Stop on weight, on or off.
    SetStopOnWeight {
        /// On.
        on: bool,
    },
    /// Auto-tare, on or off.
    SetAutoTare {
        /// On.
        on: bool,
    },
    /// One Quick Controls machine setting. No wire form.
    SetQc {
        /// Which setting.
        field: QcField,
        /// Its value.
        value: f32,
    },
    /// Brew's grind, as text.
    SetGrind {
        /// The grind as typed or recorded (`"14.5"`, `"2.1.3"`, `"4⅓"`).
        grind: String,
    },
    /// This cup's values a remote sets on the hub (#662, #663): only what
    /// the user changed (each `None` is left as it is), the yield in grams
    /// or as a ratio. The hub sets them through the same setters as its own
    /// Brew screen.
    AdjustCup {
        /// The changed values.
        changes: CupChanges,
    },
    /// Clear one of this cup's values (↺), or end them all (Reset) with none.
    ResetCup {
        /// The value to clear; `None` = all.
        field: Option<CupField>,
    },
    /// Quick Controls' Save, on the hub's own library.
    QuickSave {
        /// A copy's name (a built-in's copy, or Save as new); `None` to save.
        copy_name: Option<String>,
        /// Save as new rather than a built-in's copy.
        as_new: bool,
        /// To the profile, also with a recipe armed ("Save to profile
        /// instead…"). With a `copy_name`, `false` is a built-in recipe's copy.
        to_profile: bool,
    },
}

/// Where and when a remote's recipe tap was made: the hub acts on it only
/// while that is still what its run shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeTap {
    /// The run shown, `run:<uuid-v7>`.
    pub run: String,
    /// The step the tap means (for a Redo, the done step before).
    pub step: String,
    /// When it was made, ms on the **hub's** monotonic clock, as the remote
    /// reads it from the hub's frames. A link can hold a frame back for tens
    /// of seconds, so the hub refuses an old one.
    pub tapped_ms: u64,
}

/// What a [`RelayCommand::SetSteamStep`] sets, in the whole grams or seconds
/// a step holds. The hub's core knows the step, so the range is its check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteamStepSet {
    /// Milk, g.
    MilkG(u16),
    /// Steam time, s.
    SteamS(u16),
}

/// What a [`RelayCommand::SetBrewDose`] sets. The hub's core checks the range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrewDoseSet {
    /// Coffee, in tenths of a gram.
    pub tenths_g: u16,
    /// Keep the recipe's water, or scale it with the dose; `None` leaves
    /// that as it is on the hub.
    pub keep_water: Option<bool>,
}

/// What a [`RelayCommand::SetShotStep`] sets. The hub's core checks the range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotStepSet {
    /// The dose, in tenths of a gram; `None` goes back (↺).
    Dose(Option<u16>),
    /// The yield, in tenths of a gram; `None` goes back (↺).
    Yield(Option<u16>),
    /// The yield as a ratio, in hundredths: `225` is 1:2.25.
    Ratio(u16),
    /// Keep the recipe's yield (`true`), or scale it with the dose.
    KeepYield(bool),
    /// Reset all: every value set for this cup goes back.
    Reset,
}

/// What a [`RelayCommand::RecipeStep`] asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecipeStepAction {
    /// End the current hand step.
    Next,
    /// Skip the current step.
    Skip,
    /// Back to the previous step.
    Back,
    /// Redo the previous done step, or an unconfirmed one.
    Redo,
    /// Mark an unconfirmed step done.
    Done,
    /// Begin an armed recipe. Never a machine flow.
    Start,
    /// Start the current machine step's flow on the DE1. Its own word, so
    /// that a second Start on a recipe that begins with steam never steams.
    StartMachine,
    /// An editor of the step's values was opened on the remote (#1494): hot
    /// water that would start by itself waits for a Start.
    Edit,
}

/// The actions' wire names.
const RECIPE_STEP_ACTIONS: [(&str, RecipeStepAction); 8] = [
    ("next", RecipeStepAction::Next),
    ("skip", RecipeStepAction::Skip),
    ("back", RecipeStepAction::Back),
    ("redo", RecipeStepAction::Redo),
    ("done", RecipeStepAction::Done),
    ("start", RecipeStepAction::Start),
    ("startMachine", RecipeStepAction::StartMachine),
    ("edit", RecipeStepAction::Edit),
];

impl RecipeStepAction {
    fn wire_name(self) -> &'static str {
        match self {
            Self::Next => "next",
            Self::Skip => "skip",
            Self::Back => "back",
            Self::Redo => "redo",
            Self::Done => "done",
            Self::Start => "start",
            Self::StartMachine => "startMachine",
            Self::Edit => "edit",
        }
    }
}

/// The Quick Controls machine settings, each with its stepper's range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QcField {
    /// Steam duration, s.
    SteamTime,
    /// Steam flow, ml/s.
    SteamFlow,
    /// Steam temperature, °C; `0` turns the heater off.
    SteamTemp,
    /// Hot-water temperature, °C.
    HotWaterTemp,
    /// Hot-water volume, ml.
    HotWaterVolume,
    /// Flush duration, s.
    FlushTime,
    /// Flush temperature, °C.
    FlushTemp,
}

/// A command's `control` frame method and argument string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wire {
    /// The method name.
    pub method: String,
    /// The argument string (`""` for none).
    pub args: String,
}

/// What a hub makes of a relayed control.
#[derive(Debug, Clone, PartialEq)]
pub enum Decoded {
    /// A command whose arguments passed [`refusal`].
    Valid(RelayCommand),
    /// Why it won't run, worded for the remote's user.
    Invalid(String),
}

const START_SHOT: &str = "startShot";
const MACHINE_STATE: &str = "machineState";
const WAKE: &str = "wake";
const CANCEL_MAINTENANCE: &str = "cancelMaintenance";
const TARE_SCALE: &str = "tareScale";
const TARE_DOSE_SCALE: &str = "tareDoseScale";
const PICK_CONTAINER: &str = "pickContainer";
const SET_ACTIVE_PROFILE: &str = "setActiveProfile";
const SET_ACTIVE_RECIPE: &str = "setActiveRecipe";
const RECIPE_STEP: &str = "recipeStep";
const END_RECIPE: &str = "endRecipe";
const SET_STEAM_STEP: &str = "setSteamStep";
/// A `setSteamStep` or `setBrewDose` back to the recipe's own value, and a
/// `setShotStep` that resets the whole cup.
const STEAM_STEP_RESET: &str = "reset";
const SET_BREW_DOSE: &str = "setBrewDose";
/// A `setBrewDose` that keeps the recipe's water, and one that scales it.
const BREW_WATER_KEEP: &str = "keep";
const BREW_WATER_SCALE: &str = "scale";
const SET_SHOT_STEP: &str = "setShotStep";
/// What a `setShotStep` sets: each before its number or `reset`.
const SHOT_DOSE: &str = "dose:";
const SHOT_YIELD: &str = "yield:";
const SHOT_RATIO: &str = "ratio:";
/// A `setShotStep` that keeps the recipe's yield, and one that scales it.
const SHOT_KEEP: &str = "keep";
const SHOT_SCALE: &str = "scale";
/// Splits a recipe tap's arguments. A run id holds none; a step id may.
const TAP_FIELD: char = ',';
const SET_ACTIVE_BEAN: &str = "setActiveBean";
const SET_STOP_ON_WEIGHT: &str = "setStopOnWeight";
const SET_AUTO_TARE: &str = "setAutoTare";
const ADJUST_CUP: &str = "adjustCup";
const RESET_CUP: &str = "resetCup";
const SET_ACTIVE_GRINDER: &str = "setActiveGrinder";
const QUICK_SAVE: &str = "quickSave";
const SET_QC_GRIND: &str = "setQcGrind";
/// Splits a grinder pick's id from its name; neither may hold a control character.
const GRINDER_NAME: char = '\n';
const SAVE_COPY: &str = "copy:";
const SAVE_RECIPE_COPY: &str = "recipe:";
const SAVE_AS_NEW: &str = "new:";
const SAVE_TO_PROFILE: &str = "profile";

/// Every method a hub accepts.
pub const METHODS: [&str; 22] = [
    START_SHOT,
    MACHINE_STATE,
    WAKE,
    CANCEL_MAINTENANCE,
    TARE_SCALE,
    TARE_DOSE_SCALE,
    PICK_CONTAINER,
    SET_ACTIVE_PROFILE,
    SET_ACTIVE_RECIPE,
    RECIPE_STEP,
    END_RECIPE,
    SET_STEAM_STEP,
    SET_BREW_DOSE,
    SET_SHOT_STEP,
    SET_ACTIVE_BEAN,
    SET_STOP_ON_WEIGHT,
    SET_AUTO_TARE,
    ADJUST_CUP,
    RESET_CUP,
    SET_ACTIVE_GRINDER,
    QUICK_SAVE,
    SET_QC_GRIND,
];

/// The machine states a `machineState` control may carry (the shells'
/// `MachineRequest` names), and the command each decodes as.
const MACHINE_STATES: [(&str, RelayCommand); 6] = [
    ("IDLE", RelayCommand::Stop),
    ("SLEEP", RelayCommand::Sleep),
    ("FLUSH", RelayCommand::StartFlush),
    ("STEAM_RINSE", RelayCommand::StartSteamRinse),
    ("DESCALE", RelayCommand::StartDescale),
    ("CLEAN", RelayCommand::StartClean),
];

/// The machine states a `machineState` control may carry with the time it
/// was tapped, `<state>,<tapped ms>`: the starts a hub refuses when late.
const TAPPED_STATES: [&str; 2] = ["STEAM", "HOT_WATER"];

/// The machine states a `machineState` control may carry.
pub fn relayable_states() -> impl Iterator<Item = &'static str> {
    MACHINE_STATES
        .iter()
        .map(|(name, _)| *name)
        .chain(TAPPED_STATES)
}

/// `machineState`'s argument: a state of [`MACHINE_STATES`], or one of
/// [`TAPPED_STATES`] with its time.
fn machine_state(args: &str) -> Option<RelayCommand> {
    if let Some((state, tapped)) = args.split_once(TAP_FIELD) {
        let tapped_ms = tapped_ms(tapped)?;
        return match state {
            "STEAM" => Some(RelayCommand::StartSteam { tapped_ms }),
            "HOT_WATER" => Some(RelayCommand::StartHotWater { tapped_ms }),
            _ => None,
        };
    }
    MACHINE_STATES
        .iter()
        .find(|(name, _)| *name == args)
        .map(|(_, cmd)| cmd.clone())
}

/// What a start with no time, from a Crema before X61, is told.
const START_WITHOUT_TIME: &str = "Update Crema on this device to start the machine from it";

fn wire(method: &str, args: impl Into<String>) -> Option<Wire> {
    Some(Wire {
        method: method.to_owned(),
        args: args.into(),
    })
}

/// `cmd`'s wire form, or `None` for a Quick Controls machine setting, which
/// a remote keeps read-only. Nothing is checked here: a sender's own command
/// is checked with [`refusal`] where it is built.
#[must_use]
pub fn encode_command(cmd: &RelayCommand) -> Option<Wire> {
    match cmd {
        RelayCommand::StartShot { tapped_ms } => wire(START_SHOT, tapped_ms.to_string()),
        RelayCommand::Stop => wire(MACHINE_STATE, "IDLE"),
        RelayCommand::Wake => wire(WAKE, ""),
        RelayCommand::Sleep => wire(MACHINE_STATE, "SLEEP"),
        RelayCommand::StartSteam { tapped_ms } => wire(MACHINE_STATE, format!("STEAM,{tapped_ms}")),
        RelayCommand::StartHotWater { tapped_ms } => {
            wire(MACHINE_STATE, format!("HOT_WATER,{tapped_ms}"))
        }
        RelayCommand::StartFlush => wire(MACHINE_STATE, "FLUSH"),
        RelayCommand::StartSteamRinse => wire(MACHINE_STATE, "STEAM_RINSE"),
        RelayCommand::StartDescale => wire(MACHINE_STATE, "DESCALE"),
        RelayCommand::StartClean => wire(MACHINE_STATE, "CLEAN"),
        RelayCommand::CancelMaintenance => wire(CANCEL_MAINTENANCE, ""),
        RelayCommand::TareScale => wire(TARE_SCALE, ""),
        RelayCommand::TareDoseScale => wire(TARE_DOSE_SCALE, ""),
        // `<cup|dose>,<id>`; no container travels as an empty id.
        RelayCommand::PickContainer { role, id } => wire(
            PICK_CONTAINER,
            format!(
                "{}{TAP_FIELD}{}",
                role_name(*role),
                id.as_deref().unwrap_or_default()
            ),
        ),
        RelayCommand::SetActiveProfile { id } => wire(SET_ACTIVE_PROFILE, id.as_str()),
        RelayCommand::SetActiveRecipe { id } => wire(SET_ACTIVE_RECIPE, id.as_str()),
        // `<run>,<step>,<action>,<tapped ms>`.
        RelayCommand::RecipeStep { tap, action } => wire(
            RECIPE_STEP,
            format!(
                "{},{},{},{}",
                tap.run,
                tap.step,
                action.wire_name(),
                tap.tapped_ms
            ),
        ),
        // `<run>,<step>,<tapped ms>`.
        RelayCommand::EndRecipe { tap } => wire(
            END_RECIPE,
            format!("{},{},{}", tap.run, tap.step, tap.tapped_ms),
        ),
        // `<run>,<step>,<value>,<tapped ms>`: `150g`, `25s` or `reset`.
        RelayCommand::SetSteamStep { tap, set } => {
            let value = match set {
                None => STEAM_STEP_RESET.to_owned(),
                Some(SteamStepSet::MilkG(g)) => format!("{g}g"),
                Some(SteamStepSet::SteamS(s)) => format!("{s}s"),
            };
            wire(
                SET_STEAM_STEP,
                format!("{},{},{value},{}", tap.run, tap.step, tap.tapped_ms),
            )
        }
        // `<run>,<step>,<value>,<tapped ms>`: `205` (20.5 g), `205keep`,
        // `205scale` or `reset`.
        RelayCommand::SetBrewDose { tap, set } => {
            let value = match set {
                None => STEAM_STEP_RESET.to_owned(),
                Some(BrewDoseSet {
                    tenths_g,
                    keep_water,
                }) => {
                    let water = match keep_water {
                        None => "",
                        Some(true) => BREW_WATER_KEEP,
                        Some(false) => BREW_WATER_SCALE,
                    };
                    format!("{tenths_g}{water}")
                }
            };
            wire(
                SET_BREW_DOSE,
                format!("{},{},{value},{}", tap.run, tap.step, tap.tapped_ms),
            )
        }
        // `<run>,<step>,<value>,<tapped ms>`: `dose:205` (20.5 g),
        // `yield:400`, `ratio:225` (1:2.25), `dose:reset`, `keep`, `scale` or
        // `reset`.
        RelayCommand::SetShotStep { tap, set } => {
            let grams = |g: &Option<u16>| match g {
                Some(g) => g.to_string(),
                None => STEAM_STEP_RESET.to_owned(),
            };
            let value = match set {
                ShotStepSet::Dose(g) => format!("{SHOT_DOSE}{}", grams(g)),
                ShotStepSet::Yield(g) => format!("{SHOT_YIELD}{}", grams(g)),
                ShotStepSet::Ratio(r) => format!("{SHOT_RATIO}{r}"),
                ShotStepSet::KeepYield(true) => SHOT_KEEP.to_owned(),
                ShotStepSet::KeepYield(false) => SHOT_SCALE.to_owned(),
                ShotStepSet::Reset => STEAM_STEP_RESET.to_owned(),
            };
            wire(
                SET_SHOT_STEP,
                format!("{},{},{value},{}", tap.run, tap.step, tap.tapped_ms),
            )
        }
        // No bean travels as an empty argument.
        RelayCommand::SetActiveBean { id } => wire(SET_ACTIVE_BEAN, id.clone().unwrap_or_default()),
        // `<id>\n<name>`: the hub checks it is the same record (follow-up 19).
        // No grinder travels as an empty argument, like no bean.
        RelayCommand::SetActiveGrinder { id, name } => wire(
            SET_ACTIVE_GRINDER,
            match (id, name) {
                (None, _) => String::new(),
                (Some(id), None) => id.clone(),
                (Some(id), Some(name)) => format!("{id}{GRINDER_NAME}{name}"),
            },
        ),
        // `` = Save; `profile` = to the profile; `copy:<name>` = a built-in's
        // copy; `recipe:<name>` = a built-in recipe's; `new:<name>` = Save as new.
        RelayCommand::QuickSave {
            copy_name,
            as_new,
            to_profile,
        } => wire(
            QUICK_SAVE,
            match copy_name {
                None if *to_profile => SAVE_TO_PROFILE.to_owned(),
                None => String::new(),
                Some(name) if *as_new => format!("{SAVE_AS_NEW}{name}"),
                Some(name) if *to_profile => format!("{SAVE_COPY}{name}"),
                Some(name) => format!("{SAVE_RECIPE_COPY}{name}"),
            },
        ),
        RelayCommand::SetStopOnWeight { on } => wire(SET_STOP_ON_WEIGHT, on.to_string()),
        RelayCommand::SetAutoTare { on } => wire(SET_AUTO_TARE, on.to_string()),
        // No Quick Controls machine setting has a wire form (relay v4 R4).
        RelayCommand::SetQc { .. } => None,
        // The grind as text ("14.5", "2.1.3", "4⅓"), end to end (#488 round 2).
        RelayCommand::SetGrind { grind } => wire(SET_QC_GRIND, grind.as_str()),
        // The core's `CupChanges` JSON: only the values set.
        RelayCommand::AdjustCup { changes } => wire(
            ADJUST_CUP,
            serde_json::to_string(changes).unwrap_or_default(),
        ),
        RelayCommand::ResetCup { field } => {
            wire(RESET_CUP, field.map(cup_field_name).unwrap_or_default())
        }
    }
}

/// Parse a relayed control and check its arguments ([`refusal`]). Nothing
/// here runs it, and nothing here knows the hub's library: whether an id is
/// one of its records is the shell's check.
#[must_use]
pub fn decode_command(method: &str, args: &str) -> Decoded {
    match parse(method, args) {
        None => Decoded::Invalid(parse_refusal(method, args)),
        Some(cmd) => match refusal(&cmd) {
            Some(reason) => Decoded::Invalid(reason),
            None => Decoded::Valid(cmd),
        },
    }
}

fn parse(method: &str, args: &str) -> Option<RelayCommand> {
    let no_args = |cmd: RelayCommand| args.is_empty().then_some(cmd);
    let flag = || match args {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    };
    match method {
        START_SHOT => tapped_ms(args).map(|tapped_ms| RelayCommand::StartShot { tapped_ms }),
        WAKE => no_args(RelayCommand::Wake),
        CANCEL_MAINTENANCE => no_args(RelayCommand::CancelMaintenance),
        TARE_SCALE => no_args(RelayCommand::TareScale),
        TARE_DOSE_SCALE => no_args(RelayCommand::TareDoseScale),
        PICK_CONTAINER => pick_container(args),
        RESET_CUP => reset_cup(args),
        MACHINE_STATE => machine_state(args),
        SET_ACTIVE_PROFILE => Some(RelayCommand::SetActiveProfile {
            id: args.to_owned(),
        }),
        SET_ACTIVE_RECIPE => Some(RelayCommand::SetActiveRecipe {
            id: args.to_owned(),
        }),
        RECIPE_STEP => recipe_step(args),
        END_RECIPE => recipe_tap(args).map(|tap| RelayCommand::EndRecipe { tap }),
        SET_STEAM_STEP => set_steam_step(args),
        SET_BREW_DOSE => set_brew_dose(args),
        SET_SHOT_STEP => set_shot_step(args),
        SET_ACTIVE_BEAN => Some(RelayCommand::SetActiveBean {
            id: (!args.is_empty()).then(|| args.to_owned()),
        }),
        SET_ACTIVE_GRINDER => Some(grinder_pick(args)),
        SET_QC_GRIND => Some(RelayCommand::SetGrind {
            grind: args.to_owned(),
        }),
        QUICK_SAVE => quick_save(args),
        SET_STOP_ON_WEIGHT => flag().map(|on| RelayCommand::SetStopOnWeight { on }),
        SET_AUTO_TARE => flag().map(|on| RelayCommand::SetAutoTare { on }),
        ADJUST_CUP => adjust_cup(args),
        _ => None,
    }
}

/// Why [`parse`] found nothing to run.
fn parse_refusal(method: &str, args: &str) -> String {
    match method {
        START_SHOT if args.is_empty() => START_WITHOUT_TIME.to_owned(),
        START_SHOT => "startShot takes <tapped ms>".to_owned(),
        MACHINE_STATE if TAPPED_STATES.contains(&args) => START_WITHOUT_TIME.to_owned(),
        MACHINE_STATE => format!("machine state not relayable: {}", jvm::take_utf16(args, 32)),
        SET_STOP_ON_WEIGHT | SET_AUTO_TARE => format!("{method} needs true or false"),
        ADJUST_CUP => "adjustCup needs this cup's changes as JSON".to_owned(),
        PICK_CONTAINER => "pickContainer takes <cup|dose>,<container id or nothing>".to_owned(),
        RESET_CUP => "resetCup takes nothing or a cup value".to_owned(),
        RECIPE_STEP => "recipeStep takes <run>,<step>,<action>,<tapped ms>".to_owned(),
        END_RECIPE => "endRecipe takes <run>,<step>,<tapped ms>".to_owned(),
        SET_STEAM_STEP => {
            "setSteamStep takes <run>,<step>,<grams>g|<seconds>s|reset,<tapped ms>".to_owned()
        }
        SET_BREW_DOSE => {
            "setBrewDose takes <run>,<step>,<tenths of a gram>[keep|scale]|reset,<tapped ms>"
                .to_owned()
        }
        SET_SHOT_STEP => {
            "setShotStep takes <run>,<step>,dose:<tenths of a gram>|yield:<tenths of a \
             gram>|ratio:<hundredths>|dose:reset|yield:reset|keep|scale|reset,<tapped ms>"
                .to_owned()
        }
        QUICK_SAVE => {
            "quickSave takes nothing, profile, copy:<name>, recipe:<name> or new:<name>".to_owned()
        }
        _ if METHODS.contains(&method) => format!("{method} takes no arguments"),
        _ => format!("unknown relayed control: {}", jvm::take_utf16(method, 32)),
    }
}

/// A scale's wire name.
fn role_name(role: ScaleRole) -> &'static str {
    match role {
        ScaleRole::Dose => "dose",
        _ => "cup",
    }
}

/// `<cup|dose>,<id>`, the id empty for no container.
fn pick_container(args: &str) -> Option<RelayCommand> {
    let (role, id) = args.split_once(TAP_FIELD)?;
    let role = [ScaleRole::Cup, ScaleRole::Dose]
        .into_iter()
        .find(|r| role_name(*r) == role)?;
    Some(RelayCommand::PickContainer {
        role,
        id: (!id.is_empty()).then(|| id.to_owned()),
    })
}

/// `<run>,<step>,<action>,<tapped ms>`.
fn recipe_step(args: &str) -> Option<RelayCommand> {
    let (rest, tapped) = args.rsplit_once(TAP_FIELD)?;
    let (place, action) = rest.rsplit_once(TAP_FIELD)?;
    let (_, action) = RECIPE_STEP_ACTIONS.iter().find(|(n, _)| *n == action)?;
    Some(RelayCommand::RecipeStep {
        tap: tap_at(place, tapped)?,
        action: *action,
    })
}

/// `digits` alone, with no sign or point.
fn whole(digits: &str) -> Option<u16> {
    digits
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| digits.parse().ok())?
}

/// `<run>,<step>,<value>,<tapped ms>`; a value is tenths of a gram, and what
/// the water does when the tap says so.
fn set_brew_dose(args: &str) -> Option<RelayCommand> {
    let (rest, tapped) = args.rsplit_once(TAP_FIELD)?;
    let (place, value) = rest.rsplit_once(TAP_FIELD)?;
    let set = if value == STEAM_STEP_RESET {
        None
    } else {
        let (tenths, keep_water) = if let Some(tenths) = value.strip_suffix(BREW_WATER_KEEP) {
            (tenths, Some(true))
        } else if let Some(tenths) = value.strip_suffix(BREW_WATER_SCALE) {
            (tenths, Some(false))
        } else {
            (value, None)
        };
        Some(BrewDoseSet {
            tenths_g: whole(tenths)?,
            keep_water,
        })
    };
    Some(RelayCommand::SetBrewDose {
        tap: tap_at(place, tapped)?,
        set,
    })
}

/// `<run>,<step>,<value>,<tapped ms>`; a value names what it sets.
fn set_shot_step(args: &str) -> Option<RelayCommand> {
    let (rest, tapped) = args.rsplit_once(TAP_FIELD)?;
    let (place, value) = rest.rsplit_once(TAP_FIELD)?;
    let grams = |g: &str| match g {
        STEAM_STEP_RESET => Some(None),
        g => whole(g).map(Some),
    };
    let set = if let Some(g) = value.strip_prefix(SHOT_DOSE) {
        ShotStepSet::Dose(grams(g)?)
    } else if let Some(g) = value.strip_prefix(SHOT_YIELD) {
        ShotStepSet::Yield(grams(g)?)
    } else if let Some(r) = value.strip_prefix(SHOT_RATIO) {
        ShotStepSet::Ratio(whole(r)?)
    } else {
        match value {
            SHOT_KEEP => ShotStepSet::KeepYield(true),
            SHOT_SCALE => ShotStepSet::KeepYield(false),
            STEAM_STEP_RESET => ShotStepSet::Reset,
            _ => return None,
        }
    };
    Some(RelayCommand::SetShotStep {
        tap: tap_at(place, tapped)?,
        set,
    })
}

/// `<run>,<step>,<value>,<tapped ms>`; a value is digits and its unit.
fn set_steam_step(args: &str) -> Option<RelayCommand> {
    let (rest, tapped) = args.rsplit_once(TAP_FIELD)?;
    let (place, value) = rest.rsplit_once(TAP_FIELD)?;
    let set = if value == STEAM_STEP_RESET {
        None
    } else if let Some(grams) = value.strip_suffix('g') {
        Some(SteamStepSet::MilkG(whole(grams)?))
    } else {
        Some(SteamStepSet::SteamS(whole(value.strip_suffix('s')?)?))
    };
    Some(RelayCommand::SetSteamStep {
        tap: tap_at(place, tapped)?,
        set,
    })
}

/// `<run>,<step>,<tapped ms>`.
fn recipe_tap(args: &str) -> Option<RecipeTap> {
    let (place, tapped) = args.rsplit_once(TAP_FIELD)?;
    tap_at(place, tapped)
}

/// The digits of the largest `u64`.
const MAX_TAPPED_DIGITS: usize = 20;

/// A tapped time: digits only, and no more than a `u64` has.
fn tapped_ms(tapped: &str) -> Option<u64> {
    (tapped.len() <= MAX_TAPPED_DIGITS && tapped.bytes().all(|b| b.is_ascii_digit()))
        .then(|| tapped.parse().ok())?
}

/// `<run>,<step>` and the time, in digits only and no more than a `u64` has.
fn tap_at(place: &str, tapped: &str) -> Option<RecipeTap> {
    let (run, step) = place.split_once(TAP_FIELD)?;
    let tapped_ms = tapped_ms(tapped)?;
    Some(RecipeTap {
        run: run.to_owned(),
        step: step.to_owned(),
        tapped_ms,
    })
}

/// `` = none, `<id>\n<name>` = that grinder; a bare `<id>` (no name) is
/// decoded and then refused.
fn grinder_pick(args: &str) -> RelayCommand {
    if args.is_empty() {
        return RelayCommand::SetActiveGrinder {
            id: None,
            name: None,
        };
    }
    match args.split_once(GRINDER_NAME) {
        None => RelayCommand::SetActiveGrinder {
            id: Some(args.to_owned()),
            name: None,
        },
        Some((id, name)) => RelayCommand::SetActiveGrinder {
            id: Some(id.to_owned()),
            name: Some(name.to_owned()),
        },
    }
}

/// `` = Save, `profile` = to the profile, `copy:<name>` = a named copy,
/// `recipe:<name>` = the recipe's, `new:<name>` = Save as new.
fn quick_save(args: &str) -> Option<RelayCommand> {
    let mut to_profile = !args.is_empty();
    let (copy_name, as_new) = if args.is_empty() || args == SAVE_TO_PROFILE {
        (None, false)
    } else if let Some(name) = args.strip_prefix(SAVE_RECIPE_COPY) {
        to_profile = false;
        (Some(name.to_owned()), false)
    } else if let Some(name) = args.strip_prefix(SAVE_COPY) {
        (Some(name.to_owned()), false)
    } else {
        (Some(args.strip_prefix(SAVE_AS_NEW)?.to_owned()), true)
    };
    Some(RelayCommand::QuickSave {
        to_profile,
        copy_name,
        as_new,
    })
}

/// A `CupChanges` JSON object; unknown keys are an older or newer field.
fn adjust_cup(args: &str) -> Option<RelayCommand> {
    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(args).ok()?;
    let changes = serde_json::from_str::<CupChanges>(args).ok()?;
    Some(RelayCommand::AdjustCup { changes })
}

/// Nothing (all of this cup's values) or one value's name (`yield`).
fn reset_cup(args: &str) -> Option<RelayCommand> {
    if args.is_empty() {
        return Some(RelayCommand::ResetCup { field: None });
    }
    let field = CUP_FIELDS.iter().find(|f| cup_field_name(**f) == args)?;
    Some(RelayCommand::ResetCup {
        field: Some(*field),
    })
}

/// The cup values a `resetCup` can name.
const CUP_FIELDS: [CupField; 5] = [
    CupField::Dose,
    CupField::Yield,
    CupField::Ratio,
    CupField::BrewTemp,
    CupField::Preinf,
];

/// A cup value's wire name, as the core spells it (`brewTemp`).
fn cup_field_name(field: CupField) -> &'static str {
    match field {
        CupField::Dose => "dose",
        CupField::Yield => "yield",
        CupField::Ratio => "ratio",
        CupField::BrewTemp => "brewTemp",
        CupField::Preinf => "preinf",
    }
}

const MAX_ID_LENGTH: usize = 128;
const MAX_NAME_LENGTH: usize = 128;
const MAX_PREINF_S: f64 = 300.0;
/// A sanity bound, not the scale: a typed grind outside the active scale is kept (#488).
const MAX_GRIND: f64 = 10_000.0;
/// The longest grind text: the domain's `MAX_GRIND_NUMBER_LEN` (it has no separate text limit).
const MAX_GRIND_LENGTH: usize = de1_domain::MAX_GRIND_NUMBER_LEN;
/// The hot-water temperature stepper's range, °C (the shells' `QcBounds`).
const WATER_TEMP_C: (f64, f64) = (40.0, 98.0);

/// The Quick Controls table (default grind scale; the grind isn't checked
/// against it) and the hot-water volume range, built once.
static BOUNDS: LazyLock<(QuickControlBounds, StepRange)> = LazyLock::new(|| {
    (
        quick_control_bounds(),
        hot_water_bounds(&HOT_WATER_FIRMWARE).volume_ml,
    )
});

/// Why `cmd`'s arguments can't be run, or `None` to run it. The ranges are
/// the Quick Controls' own (the domain's table); a brew temperature's is the
/// domain's temperature ceiling; pre-infusion keeps the wire ceiling, since
/// its dial widens per profile. The hub clamps an accepted override into its
/// active profile's range afterwards.
#[must_use]
pub fn refusal(cmd: &RelayCommand) -> Option<String> {
    match cmd {
        RelayCommand::SetActiveProfile { id } | RelayCommand::SetActiveRecipe { id } => {
            id_refusal(id)
        }
        RelayCommand::RecipeStep { tap, .. }
        | RelayCommand::EndRecipe { tap }
        | RelayCommand::SetSteamStep { tap, .. }
        | RelayCommand::SetBrewDose { tap, .. }
        | RelayCommand::SetShotStep { tap, .. } => tap_refusal(tap),
        RelayCommand::SetActiveBean { id } | RelayCommand::PickContainer { id, .. } => {
            id.as_deref().and_then(id_refusal)
        }
        RelayCommand::SetActiveGrinder { id: None, .. } => None,
        RelayCommand::SetActiveGrinder {
            id: Some(id),
            name: None,
        } => id_refusal(id).or_else(|| Some("a grinder pick needs its name".to_owned())),
        RelayCommand::SetActiveGrinder {
            id: Some(id),
            name: Some(name),
        } => id_refusal(id).or_else(|| name_refusal(name)),
        RelayCommand::SetQc { field, value } => qc_refusal(*field, *value),
        RelayCommand::SetGrind { grind } => grind_refusal(grind),
        RelayCommand::AdjustCup { changes } => cup_refusal(changes),
        RelayCommand::QuickSave {
            copy_name, as_new, ..
        } => match copy_name {
            None => as_new.then(|| "Save as new needs a name".to_owned()),
            Some(name) if jvm::is_blank(name) => Some("a copy needs a name".to_owned()),
            Some(name) if too_long_or_control(name, MAX_NAME_LENGTH) => {
                Some("malformed name".to_owned())
            }
            Some(_) => None,
        },
        RelayCommand::StartShot { .. }
        | RelayCommand::Stop
        | RelayCommand::Wake
        | RelayCommand::Sleep
        | RelayCommand::StartSteam { .. }
        | RelayCommand::StartHotWater { .. }
        | RelayCommand::StartFlush
        | RelayCommand::StartSteamRinse
        | RelayCommand::StartDescale
        | RelayCommand::StartClean
        | RelayCommand::CancelMaintenance
        | RelayCommand::TareScale
        | RelayCommand::TareDoseScale
        | RelayCommand::SetStopOnWeight { .. }
        | RelayCommand::SetAutoTare { .. }
        | RelayCommand::ResetCup { .. } => None,
    }
}

/// A tap names a run and a step; a run id with a comma would read back as
/// another one.
fn tap_refusal(tap: &RecipeTap) -> Option<String> {
    if tap.run.contains(TAP_FIELD) {
        return Some("malformed id".to_owned());
    }
    id_refusal(&tap.run).or_else(|| id_refusal(&tap.step))
}

impl QcField {
    /// The setting's name in a refusal.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::SteamTime => "steam time",
            Self::SteamFlow => "steam flow",
            Self::SteamTemp => "steam temperature",
            Self::HotWaterTemp => "hot-water temperature",
            Self::HotWaterVolume => "hot-water volume",
            Self::FlushTime => "flush time",
            Self::FlushTemp => "flush temperature",
        }
    }

    /// The stepper's range: the Quick Controls table's, hot water's own.
    fn range(self) -> (f64, f64) {
        let (q, volume) = &*BOUNDS;
        let step = |r: &StepRange| (f64::from(r.min), f64::from(r.max));
        match self {
            Self::SteamTime => step(&q.steam_time_s),
            Self::SteamFlow => step(&q.steam_flow_ml_s),
            Self::SteamTemp => step(&q.steam_temp_c),
            Self::HotWaterTemp => WATER_TEMP_C,
            Self::HotWaterVolume => step(volume),
            Self::FlushTime => step(&q.flush_time_s),
            Self::FlushTemp => step(&q.flush_temp_c),
        }
    }
}

/// Why `value` is out of bounds for `field`, or `None`. Steam temperature
/// may also be 0 (heater off).
fn qc_refusal(field: QcField, value: f32) -> Option<String> {
    if field == QcField::SteamTemp && value == 0.0 {
        return None;
    }
    let (min, max) = field.range();
    (!within(f64::from(value), min, max)).then(|| {
        format!(
            "{} out of range: {}",
            field.label(),
            jvm::float_to_string(value)
        )
    })
}

/// A grind is text: required, no longer than a grind needs, with no control
/// or format characters anywhere (the bidi controls among them), and when it
/// reads as a number (the domain's `grind_number`: never an exponent), within
/// the sanity bound. The hub stores it trimmed.
fn grind_refusal(grind: &str) -> Option<String> {
    let text = jvm::trim(grind);
    if text.is_empty() {
        return Some("a grind is required".to_owned());
    }
    if jvm::utf16_len(text) > MAX_GRIND_LENGTH
        || grind
            .chars()
            .any(|c| jvm::is_iso_control(c) || jvm::is_bmp_format(c))
    {
        return Some("malformed grind".to_owned());
    }
    match grind_number(text) {
        Some(n) if !within(n, 0.0, MAX_GRIND) => Some(format!("grind out of range: {text}")),
        _ => None,
    }
}

fn too_long_or_control(s: &str, max: usize) -> bool {
    jvm::utf16_len(s) > max || s.chars().any(jvm::is_iso_control)
}

fn id_refusal(id: &str) -> Option<String> {
    if id.is_empty() {
        Some("an id is required".to_owned())
    } else if too_long_or_control(id, MAX_ID_LENGTH) {
        Some("malformed id".to_owned())
    } else {
        None
    }
}

fn name_refusal(name: &str) -> Option<String> {
    if jvm::is_blank(name) {
        Some("a name is required".to_owned())
    } else if too_long_or_control(name, MAX_NAME_LENGTH) {
        Some("malformed name".to_owned())
    } else {
        None
    }
}

/// Why a relayed cup change is refused: nothing set, a yield in grams and
/// as a ratio at once, or a value outside Quick Controls' range.
fn cup_refusal(c: &CupChanges) -> Option<String> {
    if *c == CupChanges::default() {
        return Some("a cup change needs a value".to_owned());
    }
    if c.yield_g.is_some() && c.ratio.is_some() {
        return Some("a yield in grams and as a ratio together".to_owned());
    }
    let q = &BOUNDS.0;
    let v = |x: Option<f32>| x.map(f64::from);
    let in_range = v(c.dose).is_none_or(|d| within_step(d, &q.dose_g))
        // The hub keeps the user's grams up to the editor's top (X15),
        // so a remote's step from a filter's 255 g is accepted too.
        && v(c.yield_g).is_none_or(|y| {
            y == 0.0 || within(y, f64::from(q.override_yield_g.min), f64::from(de1_domain::cup_yield_max_g()))
        })
        && v(c.ratio).is_none_or(|r| within_step(r, &q.ratio))
        && v(c.brew_temp).is_none_or(|t| within(t, 0.0, f64::from(MAX_TEMPERATURE_C)))
        && v(c.preinf).is_none_or(|p| within(p, 0.0, MAX_PREINF_S));
    (!in_range).then(|| "cup change out of range".to_owned())
}

fn within(v: f64, min: f64, max: f64) -> bool {
    v.is_finite() && v >= min && v <= max
}

fn within_step(v: f64, r: &StepRange) -> bool {
    within(v, f64::from(r.min), f64::from(r.max))
}
