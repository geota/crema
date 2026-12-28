package coffee.crema.machine

import coffee.crema.core.HotWaterDose
import coffee.crema.core.MachineRequest
import coffee.crema.core.RelayRecipeStepAction
import coffee.crema.core.RelayBrewDoseSet
import coffee.crema.core.RelayShotStepSet
import coffee.crema.core.RelaySteamStepSet
import coffee.crema.core.ScaleRole
import coffee.crema.profiles.ProfileBounds

/**
 * A user's intent for the machine (DE1 + scale) or for the primary-owned
 * session config. The VM's public verbs build one and hand it to
 * [MachineCommands.execute]; a primary decodes a secondary's relayed one with
 * [MachineCommandCodec] and runs it through the same [LocalMachine], so both
 * paths end in the same verb body.
 *
 * The sub-interface is the relay policy, and a subtype must pick one:
 * - [Control]: machine control. A mirror forwards it and applies nothing itself.
 * - [Config]: the primary's single-owner session config. A mirror shows it at
 *   once, forwards it, and undoes it if the primary refuses it or it never got
 *   there. On an unknown outcome it keeps it until the next config push.
 * - [LocalOnly]: never relayed. A mirror refuses it.
 *
 * Only [Relayable] commands have a wire form. [refusal] is each command's
 * argument check, which a primary runs on whatever a peer sends: the core's
 * (`de1_relay_app::refusal`, through [MachineCommandCodec]), so both shells
 * check, and word a refusal, alike.
 */
sealed interface MachineCommand {

    /** Why this command's arguments can't be run, or null to run it. */
    fun refusal(): String? = null

    /** A command with a wire form ([MachineCommandCodec]), checked by the core. */
    sealed interface Relayable : MachineCommand {
        override fun refusal(): String? = MachineCommandCodec.refusal(this)
    }

    /** Machine control, and Quick Controls' Save, which writes the hub's own
     *  library: a mirror forwards it, authority first, and applies nothing. */
    sealed interface Control : Relayable {
        /** Why a mirror must not send this, judged from its own (possibly
         *  stale) view of the machine state, or null to send it. */
        fun senderRefusal(machineState: String?): String? = null
    }

    /** Primary-owned session config: a mirror applies it optimistically. */
    sealed interface Config : Relayable

    /** Kept to the device holding the machine: a mirror refuses it. */
    sealed interface LocalOnly : MachineCommand

    /** A machine-state request the UI makes, and the DE1 state it asks for. */
    sealed interface StateRequest : Control {
        val request: MachineRequest
    }

    /** Start a shot through the owned start sequence (profile upload, guard,
     *  pre-flush). The only way a relayed command reaches Espresso. */
    data object StartShot : Control

    /** End whatever the machine is doing (shot, steam, hot water, flush). */
    data object Stop : StateRequest {
        override val request get() = MachineRequest.IDLE
    }

    /** Wake a sleeping machine, one way: the device holding it writes it only
     *  while the DE1 still sleeps, never as [Stop]'s Idle (#1301). */
    data object Wake : Control {
        override fun senderRefusal(machineState: String?): String? =
            if (machineState in ASLEEP) null else NOT_ASLEEP
    }

    data object Sleep : StateRequest {
        override val request get() = MachineRequest.SLEEP
    }

    data object StartSteam : StateRequest {
        override val request get() = MachineRequest.STEAM
    }

    data object StartHotWater : StateRequest {
        override val request get() = MachineRequest.HOT_WATER
    }

    data object StartFlush : StateRequest {
        override val request get() = MachineRequest.FLUSH
    }

    data object StartSteamRinse : StateRequest {
        override val request get() = MachineRequest.STEAM_RINSE
    }

    /** Start descaling (Settings ▸ Water, after its confirm dialog). */
    data object StartDescale : StateRequest {
        override val request get() = MachineRequest.DESCALE
    }

    /** Start the cleaning cycle (Settings ▸ Water, after its confirm dialog). */
    data object StartClean : StateRequest {
        override val request get() = MachineRequest.CLEAN
    }

    /** Cancel the maintenance cycle the core is following. */
    data object CancelMaintenance : Control

    data object TareScale : Control

    /** Tare the dose scale (#667): the core's `tare_dose_scale`, from this
     *  device or relayed from a remote, the same writes either way. */
    data object TareDoseScale : Control

    /**
     * A remote's pick of the container on one of the hub's scales, null for
     * none (#677). The hub's core decides (`hub_pick_container`); nothing is
     * sent to the scale. This device's own pick is its core's `pick_container`.
     */
    data class PickContainer(val role: ScaleRole, val containerId: String?) : Control

    /**
     * Pick one of the hub's recipes by its id (recipes-unified §7.1): the hub
     * arms it through the core's pick gate. Like [QuickSave], a remote shows
     * nothing until the hub's snapshot arrives. A pick never starts the
     * machine or a step.
     */
    data class SetActiveRecipe(val id: String) : Control

    /**
     * A remote's tap on the hub's recipe run (recipes-unified §7.1): what it
     * asks of [step] of [run], the ones it showed, at [tappedMs] on the hub's
     * clock. The hub's core decodes and applies the frame as it came
     * (`hub_apply_relay_command`), and refuses one on a step since left or
     * one the link held back.
     */
    data class RecipeStep(val run: String, val step: String, val action: RelayRecipeStepAction, val tappedMs: ULong) : Control

    /** End the hub's recipe run, from the [step] shown: as [RecipeStep]. */
    data class EndRecipe(val run: String, val step: String, val tappedMs: ULong) : Control

    /** Set Steam step [step] of the hub's run for this cup, null for the
     *  recipe's own (#1207): as [RecipeStep]. Never the hub's own steam time. */
    data class SetSteamStep(val run: String, val step: String, val set: RelaySteamStepSet?, val tappedMs: ULong) : Control

    /** Type the hand brew's dose of the hub's run for this cup, null for the
     *  weighed one or the recipe's own (#1215): as [RecipeStep]. */
    data class SetBrewDose(val run: String, val step: String, val set: RelayBrewDoseSet?, val tappedMs: ULong) : Control

    /** Change Shot step [step] of the hub's run for this cup (#1494): its
     *  dose, its yield, or whether the yield follows the dose. As [RecipeStep]. */
    data class SetShotStep(val run: String, val step: String, val set: RelayShotStepSet, val tappedMs: ULong) : Control

    /** Select the active profile. A primary refuses an id its library lacks. */
    data class SetActiveProfile(val id: String) : Config

    /** Select the active bean, or none. A primary refuses an id its library lacks. */
    data class SetActiveBean(val id: String?) : Config

    /** Select the active grinder (#488), or none. [name] is the picked
     *  record's name: a primary refuses an id that isn't one of its own live
     *  grinders, or is one under another name (a record renamed since, or
     *  another device's grinder with the same slug id; follow-up 19, review
     *  F3, F8). A pick always carries its name. */
    data class SetActiveGrinder(val id: String?, val name: String?) : Config

    data class SetStopOnWeight(val on: Boolean) : Config

    data class SetAutoTare(val on: Boolean) : Config

    /** One Quick-Controls value, inside its stepper's range. */
    data class SetQc(val field: QcField, val value: Float) : Config

    /**
     * Brew's grind (#488 round 2), as text end to end: the stepper's number
     * formatted on the active grinder's scale, or a recorded grind as it is
     * ("2.1.3", "4⅓", a "Start from this shot" grind). Grind never reaches
     * the machine: it is recorded onto the next shot. A typed grind outside
     * the active scale is kept; [refusal] is a sanity bound only. A number
     * is what the core's `grind_number` reads (REVIEW-513 follow-up 2): a
     * plain decimal or thirds, never an exponent, so "1e3" is a text grind,
     * kept as typed, as the core and the other shell read it.
     */
    data class SetGrind(val grind: String) : Config

    /** This cup's values a remote changed (#663): only those, the yield in
     *  grams or as a ratio. The device holding the machine sets each as its
     *  own Brew screen does (the core's `adjust_cup`); the relay's refusal
     *  checks the ranges. */
    data class AdjustCup(val changes: coffee.crema.core.CupChanges) : Config

    /** Clear one of this cup's values ([field], a remote's ↺), or all of them
     *  (Reset) with none (#662). */
    data class ResetCup(val field: coffee.crema.core.CupField? = null) : Config

    /**
     * Quick Controls' Save (#488, review F8): the device holding the machine
     * saves its own dials to its own bag and profile, each changed part to
     * its owner ([coffee.crema.ui.quickSavePlan]). A remote sends it rather
     * than writing its own library, which the hub never reads, and shows
     * nothing until the hub's snapshot and message arrive. [copyName] names a
     * copy (a built-in's, or "Save as new…" when [asNew]). With a recipe armed
     * the cup goes to it, unless [toProfile] ("Save to profile instead…");
     * with a [copyName] and not [toProfile], to a built-in recipe's copy (#1215).
     */
    data class QuickSave(val copyName: String?, val asNew: Boolean, val toProfile: Boolean = copyName != null) : Control

    /** The debug panel's raw Espresso request: skips the start sequence, so it
     *  never leaves the device holding the machine. */
    data object RawEspresso : LocalOnly

    /** The hot-water dose: the mode and every mode's value, one edit (spec
     *  §4). A machine setting with no wire form: a remote shows the hub's and
     *  refuses an edit ("Change on <hub>"). */
    data class SetHotWaterDose(val dose: HotWaterDose) : LocalOnly
}

/** The Quick-Controls values a mirror may set, each with its stepper's bounds
 *  (the core's table; [refusal] is the core's check). */
enum class QcField {
    STEAM_TIME,
    STEAM_FLOW,
    /** 0 turns the steam heater off; otherwise the stepper's range, which
     *  keeps out of the band the firmware snaps to off. */
    STEAM_TEMP,
    HOT_WATER_TEMP,
    /** The bare volume edit; its range is the core's hot-water volume range. */
    HOT_WATER_VOLUME,
    FLUSH_TIME,
    FLUSH_TEMP;

    /** Why [value] is out of bounds for this field, or null. */
    fun refusal(value: Float): String? = MachineCommand.SetQc(this, value).refusal()
}

private val ASLEEP = setOf("Sleep", "GoingToSleep")
/** The core's temperature ceiling (`MAX_TEMPERATURE_C`, 100 °C), the one bound
 *  for a brew temperature on every path. */
internal fun maxBrewTempC(): Double = ProfileBounds.INSTANCE.maxTemperatureC.toDouble()
