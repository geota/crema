package coffee.crema.machine

import coffee.crema.ble.proxy.ControlHurry
import coffee.crema.ui.HUB_RECIPE_BUSY
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.coroutines.CoroutineContext

/**
 * A primary's entry for a secondary's relayed control: decode, check the
 * arguments, then run it on one ordered lane on [lane] (Main, where the
 * primary's own UI runs its verbs), and answer with a typed outcome.
 *
 * Order: the relay hub hands each session's controls over one at a time, in
 * the order they arrived, and [order] admits them to the lane one at a time,
 * first come first served, so two commands from one peer apply in the order
 * it sent them and two peers never interleave. A Stop takes its turn like the
 * rest: the lane only runs short verb bodies, a recipe tap ahead of it that
 * still waits for the store is given up rather than waited for, and the stop
 * write itself still preempts at the BLE layer.
 *
 * Only an accepted command is announced ("<who> started a shot").
 */
class RelayedCommandDispatcher(
    private val machine: LocalMachine,
    /** This primary's name, for a refusal the secondary shows. */
    private val hostName: () -> String,
    /** Whether the machine reads idle or asleep: words a relayed IDLE as a
     *  wake rather than a stop. */
    private val machineIdle: () -> Boolean,
    /** Tell the other mirrors and this primary's user who drove the machine. */
    private val announce: (text: String, origin: CommandOrigin) -> Unit,
    private val log: (String) -> Unit,
    private val lane: CoroutineContext = Dispatchers.Main.immediate,
) {
    private val order = Mutex()

    suspend fun dispatch(method: String, args: String, origin: CommandOrigin): CommandOutcome {
        // Decoding crosses into the core: a throw there (a core panic) is a
        // refusal for this control, like any other, not the session's end.
        val decoded = try {
            MachineCommandCodec.decode(method, args)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            return refused(method, e.message ?: "control failed")
        }
        val valid = when (decoded) {
            is MachineCommandCodec.Decoded.Invalid -> return refused(method, decoded.reason)
            is MachineCommandCodec.Decoded.Valid -> decoded
        }
        val cmd = valid.command
        val tappedMs = valid.tappedMs
        when (cmd) {
            is MachineCommand.SetActiveRecipe ->
                return recipe(method, origin, "See if the recipe is ready on ${hostName()}") { machine.pickRecipe(cmd, origin) }
            is MachineCommand.RecipeStep, is MachineCommand.EndRecipe ->
                return recipe(method, origin, "Check the recipe on ${hostName()}") { machine.tapRecipe(cmd) }
            else -> Unit
        }
        return order.withLock { withContext(lane) { run(method, cmd, origin, tappedMs) } }
    }

    /**
     * A recipe pick, or a tap on the run ([ask]), is taken in its turn and
     * answered once the core has it, which waits for the store. Other peers'
     * commands don't wait for that, and this peer's next one for at most
     * [RECIPE_ANSWER_MS]: one still waiting then is given up, and never acts
     * later. A Stop behind it, or the end of its session ([ControlHurry]),
     * gives it up at once. One the core has begun is waited for, so a Stop
     * always comes after it. [unsure] is what to do when it was too late to
     * give up.
     */
    private suspend fun recipe(method: String, origin: CommandOrigin, unsure: String, ask: () -> RecipePick): CommandOutcome {
        val pick = try {
            order.withLock {
                withContext(lane) {
                    machine.notePeerActivity()
                    ask()
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            return refused(method, e.message ?: "control failed")
        }
        return try {
            val hurry = currentCoroutineContext()[ControlHurry]?.now
            val answered = withTimeoutOrNull(RECIPE_ANSWER_MS) {
                if (hurry == null) pick.answer.await()
                else select<CommandOutcome?> { pick.answer.onAwait { it }; hurry.onAwait { null } }
            }
            val outcome = answered ?: when {
                pick.giveUp() -> return refused(method, HUB_RECIPE_BUSY)
                // Begun: the store is its, and the answer is near.
                hurry?.isCompleted == true -> withTimeoutOrNull(RECIPE_ANSWER_MS) { pick.answer.await() }
                else -> null
            } ?: return CommandOutcome.Unknown("No answer yet. $unsure").also { log("Relayed $method: ${it.detail}") }
            when (outcome) {
                is CommandOutcome.Refused -> refused(method, outcome.reason)
                else -> outcome.also { pick.said?.let { said -> announced(method, said, origin) } }
            }
        } catch (e: CancellationException) {
            // Nobody waits for it any more: it never acts later.
            pick.giveUp()
            throw e
        } catch (e: Throwable) {
            refused(method, e.message ?: "control failed")
        }
    }

    /** Everything here runs inside one catch: a throw anywhere before or in
     *  the command becomes a refusal for this control instead of ending the
     *  peer's session. After the command ran, nothing can turn it into one. */
    private fun run(method: String, cmd: MachineCommand.Relayable, origin: CommandOrigin, tappedMs: ULong?): CommandOutcome = try {
        runChecked(method, cmd, origin, tappedMs)
    } catch (e: CancellationException) {
        throw e
    } catch (e: Throwable) {
        refused(method, e.message ?: "control failed")
    }

    private fun runChecked(method: String, cmd: MachineCommand.Relayable, origin: CommandOrigin, tappedMs: ULong?): CommandOutcome {
        machine.notePeerActivity()
        // A remote's Coffee, Steam or Hot water (X61): late, or while this
        // hub's recipe runs, it is refused. Asked here, in its turn and right
        // before it runs, so a wait for the lane counts towards its age.
        if (tappedMs != null) machine.relayStartRefusal(tappedMs)?.let { return refused(method, it) }
        // A selection from the peer's own library that this one lacks would
        // leave the primary with no profile (or a dangling bean): refuse it
        // and change nothing here.
        machine.unknownReference(cmd, hostName())?.let { return refused(method, it) }
        // Worded against the state before the command runs.
        val phrase = phrase(cmd)
        val outcome = machine.run(cmd, origin)
        when (outcome) {
            // The command ran: a failed announcement is logged, never a refusal
            // (the remote would undo a change the hub kept).
            CommandOutcome.Accepted, is CommandOutcome.BagPicked -> {
                if (phrase != null) announced(method, phrase, origin)
            }
            is CommandOutcome.Refused -> log("Relayed $method refused: ${outcome.reason}")
            is CommandOutcome.Unknown -> log("Relayed $method: ${outcome.detail}")
        }
        return outcome
    }

    /** Say what [origin] did ("<who> started steam"). */
    private fun announced(method: String, phrase: String, origin: CommandOrigin) {
        if (origin.id == null) return
        runCatching { announce("${origin.name ?: "A remote"} $phrase", origin) }
            .onFailure { log("Relayed $method ran, but announcing it failed: ${it.message}") }
    }

    private fun refused(method: String, reason: String): CommandOutcome.Refused {
        log("Relayed $method refused: $reason")
        return CommandOutcome.Refused(reason)
    }

    /** The predicate of "<who> …" for a command worth announcing, else null. */
    private fun phrase(cmd: MachineCommand.Relayable): String? = when (cmd) {
        MachineCommand.StartShot -> "started a shot"
        MachineCommand.Stop -> if (machineIdle()) "woke the machine" else "stopped the machine"
        MachineCommand.Wake -> "woke the machine"
        MachineCommand.Sleep -> "put the machine to sleep"
        MachineCommand.StartSteam, MachineCommand.StartSteamRinse -> "started steam"
        MachineCommand.StartHotWater -> "started hot water"
        MachineCommand.StartFlush -> "started a flush"
        MachineCommand.TareScale -> "tared the scale"
        MachineCommand.TareDoseScale -> "tared the dose scale"
        MachineCommand.StartDescale, MachineCommand.StartClean, MachineCommand.CancelMaintenance -> null
        // Its own message reaches the hub's user; the snapshot shows the rest.
        is MachineCommand.QuickSave, is MachineCommand.SetActiveRecipe, is MachineCommand.RecipeStep, is MachineCommand.EndRecipe -> null
        is MachineCommand.Config -> null
    }

    private companion object {
        /** How long a recipe pick's or tap's answer waits for the store. */
        const val RECIPE_ANSWER_MS = 400L
    }
}
