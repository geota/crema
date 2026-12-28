package coffee.crema.machine

import coffee.crema.core.MachineRequest
import coffee.crema.ui.sameRecord
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Deferred

/** How a [MachineCommand] ended. */
sealed interface CommandOutcome {
    data object Accepted : CommandOutcome

    /**
     * Accepted: a peer's bag pick, with the core's [selection] (its message,
     * notices and the change it made; review F6, SF4). The hub sends it back
     * in the relay reply, and the remote that picked shows it, with its own
     * Undo; the hub doesn't show it.
     */
    data class BagPicked(val selection: coffee.crema.core.BagSelection) : CommandOutcome

    /** Not applied, with a reason for the person who asked. */
    data class Refused(val reason: String) : CommandOutcome

    /** Sent, but no answer came back: the primary may or may not have run it.
     *  Never replayed; the next config push or state update shows the truth. */
    data class Unknown(val detail: String) : CommandOutcome
}

/** The peer a relayed command came from, as its session identified itself. */
data class CommandOrigin(val id: String?, val name: String?)

/**
 * Where the VM's verbs send their commands: [LocalMachine] on a device that
 * holds (or could hold) the machine, [RelayMachine] on a mirror. The proxy
 * controller picks one with the transport on each mode switch.
 */
interface MachineCommands {
    /**
     * Run [cmd] for this device's user, who is told about a refusal. Locally the
     * command runs before this returns, on the caller's thread; on a mirror the
     * outcome arrives after the round trip. [onOutcome] gets it either way.
     */
    fun execute(cmd: MachineCommand, onOutcome: (CommandOutcome) -> Unit = {})
}

/**
 * What this device does for each command: the VM's verb bodies. [LocalMachine]
 * calls them for this device's UI and for a peer's relayed commands alike.
 * Called on the Main thread.
 */
interface MachineActions {
    /** The grinder whose collar sets Brew's grind on this device now (follow
     *  mode), by name, or null: a peer's grind dial is refused meanwhile
     *  (grinder-ble owner decision 5). */
    fun grindFollowedBy(): String? = null

    /** Why a peer's dial or reset of this cup is refused now, in the core's words, or null:
     *  the values are a recipe's (#1494), which only [MachineCommand.SetShotStep] names. */
    fun remoteCupRefusal(): String? = null

    /** Start a shot, or say why not (one already starting or running, no
     *  profile, the step cap, a required scale missing). [tappedHere]: on
     *  this device, not on a remote. */
    fun applyStartShot(tappedHere: Boolean): CommandOutcome

    /** Why a remote's start tapped at [tappedMs] on this hub's clock isn't
     *  run now (X61: the core's `hub_relay_start_refusal`), or null. */
    fun relayStartRefusal(tappedMs: ULong): String?

    /** A user's machine-state request: cancels a pending shot start, then writes.
     *  Why the core refused it, already told to this device's user, or null. */
    fun applyMachineState(request: MachineRequest): String?

    /** The core's one-way wake (`CremaCore::request_wake`): written only to a
     *  DE1 still asleep at the write, stopping nothing. False when it is
     *  already awake. */
    fun applyWake(): Boolean

    fun applyCancelMaintenance()

    fun applyTareScale()

    /** Tare the dose scale: the core's `tare_dose_scale` (#667). */
    fun applyTareDoseScale()

    /** A remote's pick of the container on [role]'s scale, null for none
     *  (#677): the core's `hub_pick_container`, refused with its reason. It
     *  takes its turn behind this device's own picks, and answers once done. */
    fun applyContainerPick(role: coffee.crema.core.ScaleRole, containerId: String?): Deferred<CommandOutcome>

    /** A new hot-water dose on the device holding the machine: store it,
     *  push it to the core, show it to remotes. */
    fun applyHotWaterDose(dose: coffee.crema.core.HotWaterDose)

    /** The visible half of a config change on the device that owns the
     *  config: update the UI state now. (A remote shows its relayed edits in
     *  its mirror slice instead.) */
    fun showConfig(cmd: MachineCommand.Config)

    /** The rest of a config change on the device that owns the config: persist
     *  it, write the machine, push it to mirrors. For a peer's bag pick
     *  ([relayed]), returns the core's selection for the peer to show (F6)
     *  instead of showing it here; null otherwise. */
    fun commitConfig(cmd: MachineCommand.Config, relayed: Boolean = false): coffee.crema.core.BagSelection?

    fun hasProfile(id: String): Boolean

    fun hasBean(id: String): Boolean

    /** This device's live grinder [id] (#488), or null when it has none. */
    fun liveGrinder(id: String): coffee.crema.core.Grinder? = null

    /** Quick Controls' Save on this device's own bag, recipe and profile
     *  (#488, review F8), after the cup changes already on their way to the
     *  core. [done] hears how it went, on Main: refused when there is nothing
     *  to save. */
    fun applyQuickSave(save: MachineCommand.QuickSave, done: (CommandOutcome) -> Unit) =
        done(CommandOutcome.Refused("Nothing to save"))

    /** A peer used Crema to drive this machine: presence at the machine. */
    fun notePeerActivity()

    /** The config is loaded: a relayed config edit can be applied and kept
     *  (before that, the prefs load would overwrite it after the reply). */
    fun configReady(): Boolean = true

    /** [origin] (a peer or a hub) picks profile [id]: why it may not now (something is
     *  being made here, or a recipe is in progress), worded for whoever asked. Null = it
     *  may, and an armed recipe has been left for it: the pick is made next. */
    fun leaveForProfilePick(id: String, origin: coffee.crema.core.PickOrigin): String? = null

    /**
     * A peer's pick of this device's recipe [id] (recipes-unified §7.1), from
     * the peer [remote]: checked by the core's gate before this returns, then
     * armed and selected here. Refused, nothing has changed. It never starts
     * the machine or a step, and never ends a run in progress.
     */
    fun applyRecipePick(id: String, remote: String): RecipePick =
        RecipePick.refused("This device can’t take a recipe from a remote")

    /**
     * A peer's tap [tap] on this device's recipe run (§7.1): a
     * [MachineCommand.RecipeStep], [MachineCommand.EndRecipe], [MachineCommand.SetSteamStep],
     * [MachineCommand.SetBrewDose] or [MachineCommand.SetShotStep], whose frame the core decodes, checks and applies (`hub_apply_relay_command`).
     */
    fun applyRecipeTap(tap: MachineCommand.Control): RecipePick =
        RecipePick.refused("This device can’t take a recipe from a remote")
}

/**
 * A peer's recipe or container pick, or its tap on the run, on its way to the core.
 * [answer] is the core's; [said] is what to announce once it is accepted
 * ("started steam"), if anything.
 */
class RecipePick(val answer: Deferred<CommandOutcome>, val said: String? = null) {
    companion object {
        fun refused(why: String) = RecipePick(CompletableDeferred(CommandOutcome.Refused(why)))
    }
}

/**
 * Runs commands on this device. [run] is the one dispatch table: the VM's verbs
 * and a primary's relayed commands both end there.
 */
class LocalMachine(
    private val actions: MachineActions,
    private val notify: (String) -> Unit,
    /** This device's name, for a refusal a peer shows. */
    private val hostName: () -> String = { "The hub" },
    /** Tell this device's user why their shot start was refused: the Brew
     *  status card, where the shell has one, else [notify]. */
    private val startRefused: (String) -> Unit = notify,
) : MachineCommands {

    override fun execute(cmd: MachineCommand, onOutcome: (CommandOutcome) -> Unit) {
        // Its answer takes a moment.
        if (cmd is MachineCommand.QuickSave) {
            return actions.applyQuickSave(cmd) { outcome ->
                if (outcome is CommandOutcome.Refused) notify(outcome.reason)
                onOutcome(outcome)
            }
        }
        val outcome = run(cmd, origin = null)
        if (outcome is CommandOutcome.Refused) {
            if (cmd == MachineCommand.StartShot) startRefused(outcome.reason) else notify(outcome.reason)
        }
        onOutcome(outcome)
    }

    /** Run [cmd] for this device's UI ([origin] null) or for a peer. */
    fun run(cmd: MachineCommand, origin: CommandOrigin?): CommandOutcome = when (cmd) {
        MachineCommand.StartShot -> actions.applyStartShot(tappedHere = origin == null)
        is MachineCommand.StateRequest -> machineState(cmd.request, origin)
        // Here an awake DE1 is what was wanted; a peer hears its tap did nothing.
        MachineCommand.Wake ->
            if (actions.applyWake() || origin == null) CommandOutcome.Accepted else CommandOutcome.Refused(NOT_ASLEEP)
        MachineCommand.CancelMaintenance -> accepted { actions.applyCancelMaintenance() }
        MachineCommand.TareScale -> accepted { actions.applyTareScale() }
        MachineCommand.TareDoseScale -> accepted { actions.applyTareDoseScale() }
        // Only a peer sends it, and its answer takes a moment: [pickContainer].
        is MachineCommand.PickContainer -> CommandOutcome.Refused("Pick it on the scale")
        // Its answer takes a moment: [execute] and [quickSave].
        is MachineCommand.QuickSave -> CommandOutcome.Refused("Save it in Brew")
        // Only a peer sends it, and its answer takes a moment: [pickRecipe].
        is MachineCommand.SetActiveRecipe -> CommandOutcome.Refused("Pick it in Brew")
        // The hub's core applies a peer's frame itself: [tapRecipe].
        is MachineCommand.RecipeStep, is MachineCommand.EndRecipe, is MachineCommand.SetSteamStep, is MachineCommand.SetBrewDose, is MachineCommand.SetShotStep ->
            CommandOutcome.Refused("Do this on the device running the recipe")
        // A peer's config edit before this device loaded its config would be
        // overwritten by the load after its reply (review 17).
        is MachineCommand.Config -> {
            // A peer's grind dial while this device's grinder collar sets the
            // grind (owner decision 5): refused with the hub's words.
            val followed = if (origin != null && cmd is MachineCommand.SetGrind) actions.grindFollowedBy() else null
            // A recipe's shot changes only by its name, and not once it started (#1494).
            val locked = if (origin != null && (cmd is MachineCommand.AdjustCup || cmd is MachineCommand.ResetCup)) actions.remoteCupRefusal() else null
            when {
                origin != null && !actions.configReady() -> CommandOutcome.Refused("${hostName()} is starting up")
                followed != null -> CommandOutcome.Refused(grindFollowsMessage(followed, hostName()))
                locked != null -> CommandOutcome.Refused(locked)
                else -> {
                    // A peer's profile pick while something is made here
                    // (brew-modes §4). Asked last: allowed, it leaves an armed recipe.
                    if (origin != null && cmd is MachineCommand.SetActiveProfile) {
                        actions.leaveForProfilePick(cmd.id, coffee.crema.core.PickOrigin.Relay(origin.id.orEmpty()))?.let { return CommandOutcome.Refused(it) }
                    }
                    actions.showConfig(cmd)
                    // A peer's bag pick answers with what it changed (F6).
                    actions.commitConfig(cmd, relayed = origin != null)?.let { CommandOutcome.BagPicked(it) }
                        ?: CommandOutcome.Accepted
                }
            }
        }
        MachineCommand.RawEspresso -> machineState(MachineRequest.ESPRESSO, origin)
        is MachineCommand.SetHotWaterDose -> accepted { actions.applyHotWaterDose(cmd.dose) }
    }

    /** A peer's recipe pick, and its answer once the recipe is armed here. */
    fun pickRecipe(cmd: MachineCommand.SetActiveRecipe, origin: CommandOrigin): RecipePick =
        if (!actions.configReady()) RecipePick.refused("${hostName()} is starting up")
        else actions.applyRecipePick(cmd.id, origin.id.orEmpty())

    /** A peer's pick of the container on a scale, and its answer once it's done here. */
    fun pickContainer(cmd: MachineCommand.PickContainer): RecipePick =
        RecipePick(actions.applyContainerPick(cmd.role, cmd.containerId))

    /** A peer's Save, and its answer once this device saved. */
    fun quickSave(cmd: MachineCommand.QuickSave): RecipePick {
        if (!actions.configReady()) return RecipePick.refused("${hostName()} is starting up")
        val answer = CompletableDeferred<CommandOutcome>()
        actions.applyQuickSave(cmd) { answer.complete(it) }
        return RecipePick(answer)
    }

    /** Why a peer's start tapped at [tappedMs] isn't run now, or null (X61). */
    fun relayStartRefusal(tappedMs: ULong): String? = actions.relayStartRefusal(tappedMs)

    /** A peer's tap on the recipe run: checked and applied by the core. */
    fun tapRecipe(tap: MachineCommand.Control): RecipePick =
        if (!actions.configReady()) RecipePick.refused("${hostName()} is starting up")
        else actions.applyRecipeTap(tap)

    /** Why a peer's [cmd] names something this device doesn't have (a profile
     *  or bean from the peer's own library), or null. [hostName] words it. */
    fun unknownReference(cmd: MachineCommand.Relayable, hostName: String): String? = when (cmd) {
        is MachineCommand.SetActiveProfile ->
            if (actions.hasProfile(cmd.id)) null else "That profile isn’t on $hostName"
        is MachineCommand.SetActiveBean ->
            cmd.id?.takeUnless { actions.hasBean(it) }?.let { "That bean isn’t on $hostName" }
        // The same record, not just the id (follow-up 19): ids are slugs of
        // the first name, so a grinder renamed here since, or another
        // device's grinder of that name, shares the id with another record.
        is MachineCommand.SetActiveGrinder -> cmd.id?.let { id ->
            val own = actions.liveGrinder(id)
            when {
                own == null -> "That grinder isn’t on $hostName"
                !own.sameRecord(id, cmd.name) -> "That grinder is “${own.name.trim()}” on $hostName now"
                else -> null
            }
        }
        MachineCommand.StartShot, is MachineCommand.StateRequest, MachineCommand.Wake, MachineCommand.CancelMaintenance,
        // The hub's core checks a container itself.
        MachineCommand.TareScale, MachineCommand.TareDoseScale, is MachineCommand.PickContainer, is MachineCommand.QuickSave, is MachineCommand.SetActiveRecipe,
        is MachineCommand.RecipeStep, is MachineCommand.EndRecipe, is MachineCommand.SetSteamStep, is MachineCommand.SetBrewDose, is MachineCommand.SetShotStep, is MachineCommand.SetStopOnWeight,
        is MachineCommand.SetAutoTare, is MachineCommand.SetQc, is MachineCommand.SetGrind, is MachineCommand.AdjustCup,
        is MachineCommand.ResetCup -> null
    }

    /** A peer's command is about to run here. */
    fun notePeerActivity() = actions.notePeerActivity()

    /** A refusal has been shown here by its event; a peer is told in its answer. */
    private fun machineState(request: MachineRequest, origin: CommandOrigin?): CommandOutcome {
        val refusal = actions.applyMachineState(request)
        return if (refusal == null || origin == null) CommandOutcome.Accepted else CommandOutcome.Refused(refusal)
    }

    private inline fun accepted(block: () -> Unit): CommandOutcome {
        block()
        return CommandOutcome.Accepted
    }
}

/** Why a remote's Wake did nothing. */
internal const val NOT_ASLEEP = "The machine isn’t asleep"

/** Owner decision 5's words: "The grind follows Motto 80 on Kitchen tablet". */
fun grindFollowsMessage(grinder: String, host: String): String = "The grind follows $grinder on $host"

