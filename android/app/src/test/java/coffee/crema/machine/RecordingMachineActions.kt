package coffee.crema.machine

import coffee.crema.core.MachineRequest
import java.util.concurrent.CopyOnWriteArrayList

/**
 * [MachineActions] that records what ran, and on which thread: the verb bodies
 * a test's [LocalMachine] or [RelayMachine] reached. [startShot] is what a
 * start answers; [profiles] / [beans] are this device's library.
 */
internal class RecordingMachineActions(
    var startShot: CommandOutcome = CommandOutcome.Accepted,
    val profiles: MutableSet<String> = mutableSetOf("p-1"),
    val beans: MutableSet<String> = mutableSetOf("bean-1"),
    /** This device's live grinders. */
    val grinders: MutableList<coffee.crema.core.Grinder> = mutableListOf(
        coffee.crema.core.Grinder(id = "grinder:niche-zero", name = "Niche Zero", scale = coffee.crema.beans.DEFAULT_GRIND_SCALE, updatedAt = 1L),
    ),
) : MachineActions {
    /** Verb bodies that ran, in order. */
    val applied = CopyOnWriteArrayList<String>()

    /** The thread each one ran on. */
    val threads = CopyOnWriteArrayList<String>()

    /** What [relayStartRefusal] answers, and the times it was asked with. */
    var startRefusal: String? = null
    val startTaps = CopyOnWriteArrayList<ULong>()

    /** Config shown (the visible half). */
    val shown = CopyOnWriteArrayList<MachineCommand.Config>()

    var peerActivity = 0

    /** What [configReady] answers. */
    var configLoaded = true

    /** Hooks that throw instead of answering: `"notePeerActivity"`, `"hasProfile"`. */
    val throwing: MutableSet<String> = mutableSetOf()

    /** What a peer's recipe pick answers, when it does. */
    var recipePick: kotlinx.coroutines.CompletableDeferred<CommandOutcome> = kotlinx.coroutines.CompletableDeferred(CommandOutcome.Accepted)

    override fun applyRecipePick(id: String, remote: String): RecipePick {
        applied += "recipePick($id, $remote)"
        threads += Thread.currentThread().name
        return RecipePick(recipePick)
    }

    private fun maybeThrow(hook: String) {
        if (hook in throwing) throw IllegalStateException("$hook failed")
    }

    private fun ran(what: String) {
        applied += what
        // Coroutine debug mode appends " @coroutine#N" to the thread name.
        threads += Thread.currentThread().name.substringBefore(" @")
    }

    /** Whether each start was tapped here. */
    val startsTappedHere = mutableListOf<Boolean>()

    override fun applyStartShot(tappedHere: Boolean): CommandOutcome = startShot.also {
        startsTappedHere += tappedHere
        ran("startShot")
    }
    override fun relayStartRefusal(tappedMs: ULong): String? {
        startTaps += tappedMs
        return startRefusal
    }
    /** Why the core refuses a machine request, if it does. */
    var stateRefusal: String? = null
    override fun applyMachineState(request: MachineRequest): String? {
        ran("machineState($request)")
        return stateRefusal
    }

    /** Whether [applyWake] finds the DE1 asleep. */
    var asleep = true

    override fun applyWake(): Boolean {
        ran("wake")
        return asleep
    }

    override fun applyCancelMaintenance() = ran("cancelMaintenance")
    override fun applyTareScale() = ran("tareScale")
    override fun applyTareDoseScale() = ran("tareDoseScale")

    /** What a peer's container pick answers. */
    var containerPick: CommandOutcome = CommandOutcome.Accepted
    override fun applyContainerPick(role: coffee.crema.core.ScaleRole, containerId: String?) =
        kotlinx.coroutines.CompletableDeferred(containerPick).also { ran("pickContainer($role, $containerId)") }
    override fun applyHotWaterDose(dose: coffee.crema.core.HotWaterDose) = ran("hotWaterDose($dose)")

    override fun showConfig(cmd: MachineCommand.Config) {
        shown += cmd
    }

    /** What a peer's bag pick answers ([commitConfig] with `relayed`): the core's selection, or none. */
    var picked: coffee.crema.core.BagSelection? = null

    override fun commitConfig(cmd: MachineCommand.Config, relayed: Boolean): coffee.crema.core.BagSelection? {
        ran("commit($cmd)")
        return picked?.takeIf { relayed && cmd is MachineCommand.SetActiveBean }
    }
    override fun hasProfile(id: String): Boolean {
        maybeThrow("hasProfile")
        return id in profiles
    }
    override fun hasBean(id: String) = id in beans
    override fun liveGrinder(id: String) = grinders.firstOrNull { it.id == id }
    override fun configReady() = configLoaded

    /** What [leaveForProfilePick] answers: the lock's note while a shot or guided brew runs here. */
    var pickLock: String? = null

    override fun leaveForProfilePick(id: String, origin: coffee.crema.core.PickOrigin) = pickLock

    override fun notePeerActivity() {
        maybeThrow("notePeerActivity")
        peerActivity++
    }
}
