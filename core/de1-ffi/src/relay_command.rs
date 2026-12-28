//! The relayed-command codec and refusal rules for the Android shell:
//! UniFFI mirrors of [`de1_relay_app`]'s types and its four calls. Kotlin's
//! `MachineCommandCodec` and `MachineCommand.refusal()` delegate here, so the
//! wire form and the refusal texts are the core's.
//!
//! Kotlin strings cross as UTF-8, which can't carry a lone surrogate; the
//! shell replaces one with U+FFFD before calling (a well-formed string
//! crosses unchanged, and its length in UTF-16 units stays the same).

use de1_relay_app as app;

/// A relayed command ([`app::RelayCommand`]).
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum RelayCommand {
    /// Start a shot through the hub's start sequence.
    StartShot {
        /// When it was tapped, on the hub's clock (ms).
        tapped_ms: u64,
    },
    /// End whatever the machine is doing.
    Stop,
    /// Wake the machine if it is still asleep.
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
    /// Cancel the maintenance cycle.
    CancelMaintenance,
    /// Tare the scale.
    TareScale,
    /// Tare the hub's dose scale (#667).
    TareDoseScale,
    /// Pick the container on one of the hub's scales, or none (#677).
    PickContainer {
        /// The scale it is on.
        role: RelayScaleRole,
        /// One of the hub's containers; none for no container.
        id: Option<String>,
    },
    /// Select the active profile.
    SetActiveProfile {
        /// The profile id.
        id: String,
    },
    /// Pick one of the hub's recipes.
    SetActiveRecipe {
        /// The recipe id.
        id: String,
    },
    /// A tap on the hub's recipe run, which the hub's core applies
    /// (`hub_apply_relay_command_json`).
    RecipeStep {
        /// The run shown when it was tapped.
        run: String,
        /// The step it means.
        step: String,
        /// What it asks of that step.
        action: RelayRecipeStepAction,
        /// When, ms on the hub's monotonic clock.
        tapped_ms: u64,
    },
    /// End the hub's recipe run, from the step shown.
    EndRecipe {
        /// The run shown when it was tapped.
        run: String,
        /// The step shown.
        step: String,
        /// When, ms on the hub's monotonic clock.
        tapped_ms: u64,
    },
    /// Set a Steam step of the hub's run for this cup, which the hub's core
    /// applies as it does a [`Self::RecipeStep`] (#1207).
    SetSteamStep {
        /// The run shown when it was tapped.
        run: String,
        /// Its Steam step.
        step: String,
        /// The value; none goes back to the recipe's.
        set: Option<RelaySteamStepSet>,
        /// When, ms on the hub's monotonic clock.
        tapped_ms: u64,
    },
    /// Type the hand brew's dose of the hub's run for this cup, which the
    /// hub's core applies as it does a [`Self::RecipeStep`] (#1215).
    SetBrewDose {
        /// The run shown when it was tapped.
        run: String,
        /// Its step.
        step: String,
        /// The dose; none goes back to the weighed one or the recipe's.
        set: Option<RelayBrewDoseSet>,
        /// When, ms on the hub's monotonic clock.
        tapped_ms: u64,
    },
    /// Set the dose or yield of the hub's run's one Shot step for this cup,
    /// which the hub's core applies as it does a [`Self::RecipeStep`] (#1494).
    SetShotStep {
        /// The run shown when it was tapped.
        run: String,
        /// Its Shot step.
        step: String,
        /// What it sets.
        set: RelayShotStepSet,
        /// When, ms on the hub's monotonic clock.
        tapped_ms: u64,
    },
    /// Select the active bean, or none.
    SetActiveBean {
        /// The bean id.
        id: Option<String>,
    },
    /// Select the active grinder, or none.
    SetActiveGrinder {
        /// The grinder id.
        id: Option<String>,
        /// The picked record's name.
        name: Option<String>,
    },
    /// Stop on weight.
    SetStopOnWeight {
        /// On.
        on: bool,
    },
    /// Auto-tare.
    SetAutoTare {
        /// On.
        on: bool,
    },
    /// One Quick Controls machine setting (no wire form).
    SetQc {
        /// Which setting.
        field: RelayQcField,
        /// Its value.
        value: f32,
    },
    /// Brew's grind, as text.
    SetGrind {
        /// The grind.
        grind: String,
    },
    /// This cup's values a remote sets on the hub, only what changed
    /// (`None` = left as it is): the core's `CupChanges`.
    AdjustCup {
        /// Dose, g.
        dose: Option<f32>,
        /// Yield, g (`0` = no weight target). Never with `ratio`.
        yield_g: Option<f32>,
        /// Yield as a ratio of the dose, the `x` of 1:x.
        ratio: Option<f32>,
        /// Brew temperature, °C.
        brew_temp: Option<f32>,
        /// Pre-infusion, s.
        preinf: Option<f32>,
    },
    /// Clear one of this cup's values, or end them all with none.
    ResetCup {
        /// The value to clear; `None` = all.
        field: Option<RelayCupField>,
    },
    /// Quick Controls' Save.
    QuickSave {
        /// A copy's name.
        copy_name: Option<String>,
        /// Save as new.
        as_new: bool,
        /// To the profile, also with a recipe armed; `false` with a
        /// `copy_name` is a built-in recipe's copy.
        to_profile: bool,
    },
}

/// Which of the hub's scales ([`de1_domain::ScaleRole`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RelayScaleRole {
    /// The scale under the group.
    Cup,
    /// The dose scale.
    Dose,
}

/// What a [`RelayCommand::SetSteamStep`] sets ([`app::SteamStepSet`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RelaySteamStepSet {
    /// Milk, in whole grams.
    MilkG {
        /// Grams.
        grams: u16,
    },
    /// Steam time, in whole seconds.
    SteamS {
        /// Seconds.
        seconds: u16,
    },
}

/// What a [`RelayCommand::SetBrewDose`] sets ([`app::BrewDoseSet`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct RelayBrewDoseSet {
    /// Coffee, in tenths of a gram.
    pub tenths_g: u16,
    /// Keep the recipe's water, or scale it with the dose; none leaves that
    /// as it is on the hub.
    pub keep_water: Option<bool>,
}

/// What a [`RelayCommand::SetShotStep`] sets ([`app::ShotStepSet`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RelayShotStepSet {
    /// The dose.
    Dose {
        /// Tenths of a gram; none goes back.
        tenths_g: Option<u16>,
    },
    /// The yield.
    Yield {
        /// Tenths of a gram; none goes back.
        tenths_g: Option<u16>,
    },
    /// The yield as a ratio.
    Ratio {
        /// Hundredths: 225 is 1:2.25.
        hundredths: u16,
    },
    /// Keep the recipe's yield, or scale it with the dose.
    KeepYield {
        /// Keep it.
        keep: bool,
    },
    /// Reset all of this cup.
    Reset,
}

impl From<RelayShotStepSet> for app::ShotStepSet {
    fn from(set: RelayShotStepSet) -> Self {
        match set {
            RelayShotStepSet::Dose { tenths_g } => Self::Dose(tenths_g),
            RelayShotStepSet::Yield { tenths_g } => Self::Yield(tenths_g),
            RelayShotStepSet::Ratio { hundredths } => Self::Ratio(hundredths),
            RelayShotStepSet::KeepYield { keep } => Self::KeepYield(keep),
            RelayShotStepSet::Reset => Self::Reset,
        }
    }
}

impl From<app::ShotStepSet> for RelayShotStepSet {
    fn from(set: app::ShotStepSet) -> Self {
        match set {
            app::ShotStepSet::Dose(tenths_g) => Self::Dose { tenths_g },
            app::ShotStepSet::Yield(tenths_g) => Self::Yield { tenths_g },
            app::ShotStepSet::Ratio(hundredths) => Self::Ratio { hundredths },
            app::ShotStepSet::KeepYield(keep) => Self::KeepYield { keep },
            app::ShotStepSet::Reset => Self::Reset,
        }
    }
}

/// What a [`RelayCommand::RecipeStep`] asks ([`app::RecipeStepAction`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RelayRecipeStepAction {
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
    /// Start the current machine step's flow on the DE1.
    StartMachine,
    /// An editor of the step's values was opened on the remote.
    Edit,
}

/// A Quick Controls machine setting ([`app::QcField`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RelayQcField {
    /// Steam duration.
    SteamTime,
    /// Steam flow.
    SteamFlow,
    /// Steam temperature.
    SteamTemp,
    /// Hot-water temperature.
    HotWaterTemp,
    /// Hot-water volume.
    HotWaterVolume,
    /// Flush duration.
    FlushTime,
    /// Flush temperature.
    FlushTemp,
}

/// One of this cup's values ([`de1_domain::CupField`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RelayCupField {
    /// Dose.
    Dose,
    /// Yield, grams.
    Yield,
    /// Yield as a ratio.
    Ratio,
    /// Brew temperature.
    BrewTemp,
    /// Pre-infusion.
    Preinf,
}

impl From<de1_domain::CupField> for RelayCupField {
    fn from(f: de1_domain::CupField) -> Self {
        use de1_domain::CupField as F;
        match f {
            F::Dose => Self::Dose,
            F::Yield => Self::Yield,
            F::Ratio => Self::Ratio,
            F::BrewTemp => Self::BrewTemp,
            F::Preinf => Self::Preinf,
        }
    }
}

impl From<RelayCupField> for de1_domain::CupField {
    fn from(f: RelayCupField) -> Self {
        match f {
            RelayCupField::Dose => Self::Dose,
            RelayCupField::Yield => Self::Yield,
            RelayCupField::Ratio => Self::Ratio,
            RelayCupField::BrewTemp => Self::BrewTemp,
            RelayCupField::Preinf => Self::Preinf,
        }
    }
}

/// A command's `control` frame method and arguments.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RelayWire {
    /// The method name.
    pub method: String,
    /// The argument string.
    pub args: String,
}

/// What a hub makes of a relayed control ([`app::Decoded`]).
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum RelayDecoded {
    /// Run it (after the shell's library check).
    Valid {
        /// The command.
        command: RelayCommand,
    },
    /// Refuse it, with this reason for the remote's user.
    Invalid {
        /// The reason.
        reason: String,
    },
}

impl From<RelayScaleRole> for de1_domain::ScaleRole {
    fn from(r: RelayScaleRole) -> Self {
        match r {
            RelayScaleRole::Cup => Self::Cup,
            RelayScaleRole::Dose => Self::Dose,
        }
    }
}

impl From<de1_domain::ScaleRole> for RelayScaleRole {
    fn from(r: de1_domain::ScaleRole) -> Self {
        match r {
            de1_domain::ScaleRole::Dose => Self::Dose,
            _ => Self::Cup,
        }
    }
}

impl From<RelaySteamStepSet> for app::SteamStepSet {
    fn from(s: RelaySteamStepSet) -> Self {
        match s {
            RelaySteamStepSet::MilkG { grams } => Self::MilkG(grams),
            RelaySteamStepSet::SteamS { seconds } => Self::SteamS(seconds),
        }
    }
}

impl From<app::SteamStepSet> for RelaySteamStepSet {
    fn from(s: app::SteamStepSet) -> Self {
        match s {
            app::SteamStepSet::MilkG(grams) => Self::MilkG { grams },
            app::SteamStepSet::SteamS(seconds) => Self::SteamS { seconds },
        }
    }
}

impl From<RelayRecipeStepAction> for app::RecipeStepAction {
    fn from(a: RelayRecipeStepAction) -> Self {
        match a {
            RelayRecipeStepAction::Next => Self::Next,
            RelayRecipeStepAction::Skip => Self::Skip,
            RelayRecipeStepAction::Back => Self::Back,
            RelayRecipeStepAction::Redo => Self::Redo,
            RelayRecipeStepAction::Done => Self::Done,
            RelayRecipeStepAction::Start => Self::Start,
            RelayRecipeStepAction::StartMachine => Self::StartMachine,
            RelayRecipeStepAction::Edit => Self::Edit,
        }
    }
}

impl From<app::RecipeStepAction> for RelayRecipeStepAction {
    fn from(a: app::RecipeStepAction) -> Self {
        match a {
            app::RecipeStepAction::Next => Self::Next,
            app::RecipeStepAction::Skip => Self::Skip,
            app::RecipeStepAction::Back => Self::Back,
            app::RecipeStepAction::Redo => Self::Redo,
            app::RecipeStepAction::Done => Self::Done,
            app::RecipeStepAction::Start => Self::Start,
            app::RecipeStepAction::StartMachine => Self::StartMachine,
            app::RecipeStepAction::Edit => Self::Edit,
        }
    }
}

impl From<RelayQcField> for app::QcField {
    fn from(f: RelayQcField) -> Self {
        match f {
            RelayQcField::SteamTime => Self::SteamTime,
            RelayQcField::SteamFlow => Self::SteamFlow,
            RelayQcField::SteamTemp => Self::SteamTemp,
            RelayQcField::HotWaterTemp => Self::HotWaterTemp,
            RelayQcField::HotWaterVolume => Self::HotWaterVolume,
            RelayQcField::FlushTime => Self::FlushTime,
            RelayQcField::FlushTemp => Self::FlushTemp,
        }
    }
}

impl From<app::QcField> for RelayQcField {
    fn from(f: app::QcField) -> Self {
        match f {
            app::QcField::SteamTime => Self::SteamTime,
            app::QcField::SteamFlow => Self::SteamFlow,
            app::QcField::SteamTemp => Self::SteamTemp,
            app::QcField::HotWaterTemp => Self::HotWaterTemp,
            app::QcField::HotWaterVolume => Self::HotWaterVolume,
            app::QcField::FlushTime => Self::FlushTime,
            app::QcField::FlushTemp => Self::FlushTemp,
        }
    }
}

impl From<RelayCommand> for app::RelayCommand {
    fn from(c: RelayCommand) -> Self {
        use RelayCommand as F;
        match c {
            F::StartShot { tapped_ms } => Self::StartShot { tapped_ms },
            F::Stop => Self::Stop,
            F::Wake => Self::Wake,
            F::Sleep => Self::Sleep,
            F::StartSteam { tapped_ms } => Self::StartSteam { tapped_ms },
            F::StartHotWater { tapped_ms } => Self::StartHotWater { tapped_ms },
            F::StartFlush => Self::StartFlush,
            F::StartSteamRinse => Self::StartSteamRinse,
            F::StartDescale => Self::StartDescale,
            F::StartClean => Self::StartClean,
            F::CancelMaintenance => Self::CancelMaintenance,
            F::TareScale => Self::TareScale,
            F::TareDoseScale => Self::TareDoseScale,
            F::PickContainer { role, id } => Self::PickContainer {
                role: role.into(),
                id,
            },
            F::SetActiveProfile { id } => Self::SetActiveProfile { id },
            F::SetActiveRecipe { id } => Self::SetActiveRecipe { id },
            F::RecipeStep {
                run,
                step,
                action,
                tapped_ms,
            } => Self::RecipeStep {
                tap: app::RecipeTap {
                    run,
                    step,
                    tapped_ms,
                },
                action: action.into(),
            },
            F::EndRecipe {
                run,
                step,
                tapped_ms,
            } => Self::EndRecipe {
                tap: app::RecipeTap {
                    run,
                    step,
                    tapped_ms,
                },
            },
            F::SetSteamStep {
                run,
                step,
                set,
                tapped_ms,
            } => Self::SetSteamStep {
                tap: app::RecipeTap {
                    run,
                    step,
                    tapped_ms,
                },
                set: set.map(Into::into),
            },
            F::SetBrewDose {
                run,
                step,
                set,
                tapped_ms,
            } => Self::SetBrewDose {
                tap: app::RecipeTap {
                    run,
                    step,
                    tapped_ms,
                },
                set: set.map(|s| app::BrewDoseSet {
                    tenths_g: s.tenths_g,
                    keep_water: s.keep_water,
                }),
            },
            F::SetShotStep {
                run,
                step,
                set,
                tapped_ms,
            } => Self::SetShotStep {
                tap: app::RecipeTap {
                    run,
                    step,
                    tapped_ms,
                },
                set: set.into(),
            },
            F::SetActiveBean { id } => Self::SetActiveBean { id },
            F::SetActiveGrinder { id, name } => Self::SetActiveGrinder { id, name },
            F::SetStopOnWeight { on } => Self::SetStopOnWeight { on },
            F::SetAutoTare { on } => Self::SetAutoTare { on },
            F::SetQc { field, value } => Self::SetQc {
                field: field.into(),
                value,
            },
            F::SetGrind { grind } => Self::SetGrind { grind },
            F::AdjustCup {
                dose,
                yield_g,
                ratio,
                brew_temp,
                preinf,
            } => Self::AdjustCup {
                changes: de1_domain::CupChanges {
                    dose,
                    yield_g,
                    ratio,
                    brew_temp,
                    preinf,
                },
            },
            F::ResetCup { field } => Self::ResetCup {
                field: field.map(Into::into),
            },
            F::QuickSave {
                copy_name,
                as_new,
                to_profile,
            } => Self::QuickSave {
                copy_name,
                as_new,
                to_profile,
            },
        }
    }
}

impl From<app::RelayCommand> for RelayCommand {
    fn from(c: app::RelayCommand) -> Self {
        use app::RelayCommand as A;
        match c {
            A::StartShot { tapped_ms } => Self::StartShot { tapped_ms },
            A::Stop => Self::Stop,
            A::Wake => Self::Wake,
            A::Sleep => Self::Sleep,
            A::StartSteam { tapped_ms } => Self::StartSteam { tapped_ms },
            A::StartHotWater { tapped_ms } => Self::StartHotWater { tapped_ms },
            A::StartFlush => Self::StartFlush,
            A::StartSteamRinse => Self::StartSteamRinse,
            A::StartDescale => Self::StartDescale,
            A::StartClean => Self::StartClean,
            A::CancelMaintenance => Self::CancelMaintenance,
            A::TareScale => Self::TareScale,
            A::TareDoseScale => Self::TareDoseScale,
            A::PickContainer { role, id } => Self::PickContainer {
                role: role.into(),
                id,
            },
            A::SetActiveProfile { id } => Self::SetActiveProfile { id },
            A::SetActiveRecipe { id } => Self::SetActiveRecipe { id },
            A::RecipeStep { tap, action } => Self::RecipeStep {
                run: tap.run,
                step: tap.step,
                action: action.into(),
                tapped_ms: tap.tapped_ms,
            },
            A::EndRecipe { tap } => Self::EndRecipe {
                run: tap.run,
                step: tap.step,
                tapped_ms: tap.tapped_ms,
            },
            A::SetSteamStep { tap, set } => Self::SetSteamStep {
                run: tap.run,
                step: tap.step,
                set: set.map(Into::into),
                tapped_ms: tap.tapped_ms,
            },
            A::SetBrewDose { tap, set } => Self::SetBrewDose {
                run: tap.run,
                step: tap.step,
                set: set.map(|s| RelayBrewDoseSet {
                    tenths_g: s.tenths_g,
                    keep_water: s.keep_water,
                }),
                tapped_ms: tap.tapped_ms,
            },
            A::SetShotStep { tap, set } => Self::SetShotStep {
                run: tap.run,
                step: tap.step,
                set: set.into(),
                tapped_ms: tap.tapped_ms,
            },
            A::SetActiveBean { id } => Self::SetActiveBean { id },
            A::SetActiveGrinder { id, name } => Self::SetActiveGrinder { id, name },
            A::SetStopOnWeight { on } => Self::SetStopOnWeight { on },
            A::SetAutoTare { on } => Self::SetAutoTare { on },
            A::SetQc { field, value } => Self::SetQc {
                field: field.into(),
                value,
            },
            A::SetGrind { grind } => Self::SetGrind { grind },
            A::AdjustCup { changes } => Self::AdjustCup {
                dose: changes.dose,
                yield_g: changes.yield_g,
                ratio: changes.ratio,
                brew_temp: changes.brew_temp,
                preinf: changes.preinf,
            },
            A::ResetCup { field } => Self::ResetCup {
                field: field.map(Into::into),
            },
            A::QuickSave {
                copy_name,
                as_new,
                to_profile,
            } => Self::QuickSave {
                copy_name,
                as_new,
                to_profile,
            },
        }
    }
}

/// `command`'s `control` frame method and arguments, or `None` for a Quick
/// Controls machine setting (no wire form). See [`app::encode_command`].
#[uniffi::export]
pub fn relay_encode_command(command: RelayCommand) -> Option<RelayWire> {
    app::encode_command(&command.into()).map(|w| RelayWire {
        method: w.method,
        args: w.args,
    })
}

/// Parse and check a relayed control. See [`app::decode_command`].
#[uniffi::export]
pub fn relay_decode_command(method: String, args: String) -> RelayDecoded {
    match app::decode_command(&method, &args) {
        app::Decoded::Valid(cmd) => RelayDecoded::Valid {
            command: cmd.into(),
        },
        app::Decoded::Invalid(reason) => RelayDecoded::Invalid { reason },
    }
}

/// Why `command`'s arguments can't be run, or `None`. See [`app::refusal`].
#[uniffi::export]
pub fn relay_command_refusal(command: RelayCommand) -> Option<String> {
    app::refusal(&command.into())
}

/// Every method a hub accepts.
#[uniffi::export]
pub fn relay_command_methods() -> Vec<String> {
    app::METHODS.iter().map(|m| (*m).to_owned()).collect()
}

/// The machine states a `machineState` control may carry.
#[uniffi::export]
pub fn relay_machine_states() -> Vec<String> {
    app::relayable_states().map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_crosses_both_ways() {
        let cmd = RelayCommand::SetActiveGrinder {
            id: Some("grinder:niche-zero".into()),
            name: Some("Niche Zero".into()),
        };
        let wire = relay_encode_command(cmd.clone()).expect("wire form");
        assert_eq!(wire.args, "grinder:niche-zero\nNiche Zero");
        assert_eq!(
            relay_decode_command(wire.method, wire.args),
            RelayDecoded::Valid { command: cmd }
        );
        assert_eq!(
            relay_command_refusal(RelayCommand::SetQc {
                field: RelayQcField::SteamTime,
                value: 121.0
            })
            .as_deref(),
            Some("steam time out of range: 121.0")
        );
        assert_eq!(relay_command_methods().len(), 22);
        assert_eq!(relay_machine_states().len(), 8);
    }
}
