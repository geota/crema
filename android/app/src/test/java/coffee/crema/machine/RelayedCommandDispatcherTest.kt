package coffee.crema.machine

import coffee.crema.core.MachineRequest
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executors
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertTrue

/** A primary's relayed-control entry: decode and check, run on the lane in
 *  order, refuse unknown references, and announce only accepted commands. */
class RelayedCommandDispatcherTest {

    /** Stands in for Main: one named thread. */
    private val laneExecutor = Executors.newSingleThreadExecutor { Thread(it, LANE) }
    private val actions = RecordingMachineActions()
    private val announced = CopyOnWriteArrayList<String>()
    private var hostNameThrows = false
    private var announceThrows = false
    private val logged = CopyOnWriteArrayList<String>()
    private val phone = CommandOrigin("phone-1", "Phone")

    private val dispatcher = RelayedCommandDispatcher(
        machine = LocalMachine(actions, notify = {}, hostName = { "Tablet" }),
        hostName = { check(!hostNameThrows) { "hostName failed" }; "Tablet" },
        announce = { text, _ -> check(!announceThrows) { "announce failed" }; announced += text },
        log = { logged += it },
        lane = laneExecutor.asCoroutineDispatcher(),
    )

    @AfterTest
    fun tearDown() {
        laneExecutor.shutdownNow()
    }

    private fun dispatch(method: String, args: String = "", origin: CommandOrigin = phone) =
        runBlocking { dispatcher.dispatch(method, args, origin) }

    /** F6: a peer's bag pick answers with the core's selection; this device's own pick doesn't. */
    @Test
    fun `a relayed bag pick answers with its selection`() {
        val selection = coffee.crema.core.BagSelection(
            change = coffee.crema.core.SelectionChange(grind = coffee.crema.core.SetTo("18")),
            undo = coffee.crema.core.SelectionChange(grind = coffee.crema.core.SetTo("15")),
            changed = true,
            message = "Bag b: Niche Zero at 18",
        )
        actions.picked = selection
        assertEquals(CommandOutcome.BagPicked(selection), dispatch("setActiveBean", "bean-1"))
        var local: CommandOutcome? = null
        LocalMachine(actions, notify = {}).execute(MachineCommand.SetActiveBean("bean-1")) { local = it }
        assertEquals(CommandOutcome.Accepted, local, "the hub's own pick shows itself")
        actions.picked = null
        assertEquals(CommandOutcome.Accepted, dispatch("setActiveBean", "bean-1"), "nothing to say: a plain accept")
    }

    /** #859: a recipe pick answers once the recipe is armed, and holds no other peer's command meanwhile. */
    @Test
    fun `a relayed recipe pick answers when the hub armed it, and another remote's Stop doesn't wait for it`() {
        assertEquals(CommandOutcome.Accepted, dispatch("setActiveRecipe", "recipe:r"))
        assertEquals("recipePick(recipe:r, phone-1)", actions.applied.single())
        assertEquals(1, actions.peerActivity)
        actions.recipePick = kotlinx.coroutines.CompletableDeferred(CommandOutcome.Refused("Finish steaming first"))
        assertEquals(CommandOutcome.Refused("Finish steaming first"), dispatch("setActiveRecipe", "recipe:r"))

        actions.recipePick = kotlinx.coroutines.CompletableDeferred()
        runBlocking {
            var answered: CommandOutcome? = null
            val pick = launch(start = CoroutineStart.UNDISPATCHED) { answered = dispatcher.dispatch("setActiveRecipe", "recipe:r", phone) }
            assertEquals(CommandOutcome.Accepted, dispatcher.dispatch("machineState", "IDLE", CommandOrigin("phone-2", "Other phone")))
            assertEquals(null, answered, "the pick still waits")
            actions.recipePick.complete(CommandOutcome.Accepted)
            pick.join()
            assertEquals(CommandOutcome.Accepted, answered)
        }
    }

    @Test
    fun `a recipe pick before this hub has loaded is refused`() {
        actions.configLoaded = false
        assertEquals(CommandOutcome.Refused("Tablet is starting up"), dispatch("setActiveRecipe", "recipe:r"))
        assertTrue(actions.applied.isEmpty())
    }

    /** Brew modes §4: a peer's profile pick waits for this hub's shot or guided brew. */
    @Test
    fun `a relayed profile pick is refused while the hub's own shot or brew runs`() {
        actions.pickLock = "Finish the current brew first"
        assertEquals(CommandOutcome.Refused("Finish the current brew first"), dispatch("setActiveProfile", "p-1"))
        assertTrue(actions.applied.none { it.startsWith("commit(") }, "nothing changed: ${actions.applied}")
        assertTrue(announced.isEmpty())
        // Only the profile: the hub's other settings still take a peer's edit.
        assertEquals(CommandOutcome.Accepted, dispatch("setActiveBean", "bean-1"))
        // The hub's own pick isn't a peer's: its picker locks its own rows.
        var local: CommandOutcome? = null
        LocalMachine(actions, notify = {}).execute(MachineCommand.SetActiveProfile("p-1")) { local = it }
        assertEquals(CommandOutcome.Accepted, local)

        actions.pickLock = null
        assertEquals(CommandOutcome.Accepted, dispatch("setActiveProfile", "p-1"))
    }

    @Test
    fun `commands run on the lane in the order they were dispatched`() {
        runBlocking {
            // Each caller reaches the lane's queue before the next starts, as
            // the hub's per-session queue hands them over.
            val jobs = (1..20).map { i ->
                launch(start = CoroutineStart.UNDISPATCHED) { dispatcher.dispatch("setQcGrind", "$i.0", phone) }
            }
            jobs.forEach { it.join() }
        }
        assertEquals((1..20).map { "commit(${MachineCommand.SetGrind("$it.0")})" }, actions.applied.toList())
        assertEquals(setOf(LANE), actions.threads.toSet(), "every command ran on the lane")
    }

    @Test
    fun `a malformed control is refused before anything runs`() {
        val outcome = assertIs<CommandOutcome.Refused>(dispatch("machineState", "AIR_PURGE"))
        assertTrue("not relayable" in outcome.reason, outcome.reason)
        assertIs<CommandOutcome.Refused>(dispatch("setQcSteamTemp", "NaN"))
        assertIs<CommandOutcome.Refused>(dispatch("writeMmr", "1"))
        assertTrue(actions.applied.isEmpty() && actions.peerActivity == 0)
    }

    @Test
    fun `a profile or bean this primary lacks is refused and nothing changes`() {
        assertEquals(CommandOutcome.Refused("That profile isn’t on Tablet"), dispatch("setActiveProfile", "p-elsewhere"))
        assertEquals(CommandOutcome.Refused("That bean isn’t on Tablet"), dispatch("setActiveBean", "bean-elsewhere"))
        assertTrue(actions.applied.isEmpty() && actions.shown.isEmpty(), "nothing shown or committed: ${actions.applied}")

        assertEquals(CommandOutcome.Accepted, dispatch("setActiveProfile", "p-1"))
        assertEquals(CommandOutcome.Accepted, dispatch("setActiveBean", "bean-1"))
        assertEquals(CommandOutcome.Accepted, dispatch("setActiveBean", ""), "clearing the bean names nothing")
        assertEquals(3, actions.applied.size)
    }

    /** Follow-up 19: a grinder pick names the same record here, by id and
     *  name; a renamed one, another device's of the same id, or a bare id is
     *  refused with a reason, and nothing changes. */
    @Test
    fun `a grinder pick must be this primary's same record`() {
        assertEquals(CommandOutcome.Refused("That grinder isn’t on Tablet"), dispatch("setActiveGrinder", "grinder:c40\nC40"))
        actions.grinders[0] = actions.grinders[0].copy(name = "Niche (old)", updatedAt = 2L)
        assertEquals(
            CommandOutcome.Refused("That grinder is “Niche (old)” on Tablet now"),
            dispatch("setActiveGrinder", "grinder:niche-zero\nNiche Zero"),
            "renamed here since the remote's copy",
        )
        val bare = assertIs<CommandOutcome.Refused>(dispatch("setActiveGrinder", "grinder:niche-zero"))
        assertTrue("needs its name" in bare.reason, bare.reason)
        assertTrue(actions.applied.isEmpty() && actions.shown.isEmpty(), "nothing shown or committed: ${actions.applied}")

        assertEquals(CommandOutcome.Accepted, dispatch("setActiveGrinder", "grinder:niche-zero\n niche (OLD) "), "trimmed, any case")
        assertEquals(CommandOutcome.Accepted, dispatch("setActiveGrinder", ""), "no grinder names nothing")
        assertEquals(2, actions.applied.size)
    }

    @Test
    fun `a refused start goes back to the sender and is not announced`() {
        actions.startShot = CommandOutcome.Refused("A shot is already starting")
        assertEquals(CommandOutcome.Refused("A shot is already starting"), dispatch("startShot", "1"))
        assertTrue(announced.isEmpty(), "$announced")

        actions.startShot = CommandOutcome.Accepted
        assertEquals(CommandOutcome.Accepted, dispatch("startShot", "1"))
        assertEquals(listOf("Phone started a shot"), announced.toList())
    }

    /** X61: an older build's raw Espresso, and a start with no tapped time,
     *  run nothing: their age can't be told. */
    @Test
    fun `an older build's raw espresso or untimed start runs nothing`() {
        for ((method, args) in listOf("machineState" to "ESPRESSO", "startShot" to "", "machineState" to "STEAM", "machineState" to "HOT_WATER")) {
            assertIs<CommandOutcome.Refused>(dispatch(method, args), "$method $args")
        }
        assertEquals(emptyList(), actions.applied.toList())
        assertEquals(emptyList(), actions.startTaps.toList(), "refused before the hub is asked")
    }

    /** X61: the hub asks about a remote's Coffee, Steam and Hot water with
     *  their tapped time, in their turn; what it refuses runs nothing and is
     *  announced to nobody, and nothing else is asked about. */
    @Test
    fun `a remote's start is run only once the hub takes its tap`() {
        actions.startRefusal = "Start it from the recipe"
        for ((method, args) in listOf("startShot" to "5", "machineState" to "STEAM,6", "machineState" to "HOT_WATER,7")) {
            assertEquals(CommandOutcome.Refused("Start it from the recipe"), dispatch(method, args), "$method $args")
        }
        assertEquals(listOf(5uL, 6uL, 7uL), actions.startTaps.toList())
        assertEquals(emptyList(), actions.applied.toList(), "nothing ran")
        assertTrue(announced.isEmpty(), "$announced")
        // Every other command, a Stop and the other flows included, runs as before.
        for ((method, args) in listOf("machineState" to "IDLE", "machineState" to "FLUSH", "machineState" to "STEAM_RINSE", "tareScale" to "")) {
            assertEquals(CommandOutcome.Accepted, dispatch(method, args), "$method $args")
        }
        assertEquals(3, actions.startTaps.size, "asked only about the starts")

        actions.startRefusal = null
        assertEquals(CommandOutcome.Accepted, dispatch("machineState", "STEAM,8"))
        assertEquals(listOf("machineState(STEAM)"), actions.applied.filter { "STEAM)" in it })
    }

    /** No relayed machine state reaches a raw Espresso write, and only the
     *  states the Android UI requests are run at all. */
    @Test
    fun `no relayed machine state is a raw espresso or a state the UI can't send`() {
        val uiStates = setOf("SLEEP", "IDLE", "STEAM", "HOT_WATER", "FLUSH", "STEAM_RINSE", "DESCALE", "CLEAN")
        for (state in MachineRequest.entries.map { it.name }) {
            // A start carries its tapped time (X61).
            val outcome = dispatch("machineState", if (state == "STEAM" || state == "HOT_WATER") "$state,1" else state)
            if (state in uiStates) assertEquals(CommandOutcome.Accepted, outcome, state)
            else assertIs<CommandOutcome.Refused>(outcome, state)
        }
        assertTrue(actions.applied.none { "ESPRESSO" in it || it == "startShot" }, "${actions.applied}")
        assertEquals(uiStates.size, actions.applied.size, "${actions.applied}")
    }

    @Test
    fun `a relayed Wake runs the one-way wake, a relayed IDLE is Stop`() {
        assertEquals(CommandOutcome.Accepted, dispatch("wake"))
        assertEquals(CommandOutcome.Accepted, dispatch("machineState", "IDLE"))
        assertEquals(listOf("wake", "machineState(IDLE)"), actions.applied.toList())
        assertEquals(listOf("Phone woke the machine", "Phone stopped the machine"), announced.toList())
    }

    /** #1301: a Wake that comes late says so, and nobody hears it woke anything. */
    @Test
    fun `a Wake that finds the machine awake is refused, and stops nothing`() {
        actions.asleep = false
        assertEquals(CommandOutcome.Refused("The machine isn’t asleep"), dispatch("wake"))
        assertEquals(listOf("wake"), actions.applied.toList())
        assertTrue(announced.isEmpty(), "$announced")
    }

    @Test
    fun `an unknown verb is refused, not read as Wake or Stop`() {
        for (method in listOf("Wake", "wakeUp", "stop")) {
            assertEquals(CommandOutcome.Refused("unknown relayed control: $method"), dispatch(method))
        }
        assertIs<CommandOutcome.Refused>(dispatch("wake", "IDLE"))
        assertTrue(actions.applied.isEmpty(), "${actions.applied}")
    }

    @Test
    fun `config edits and maintenance are not announced`() {
        dispatch("setQcGrind", "14.5")
        dispatch("machineState", "DESCALE")
        dispatch("cancelMaintenance")
        assertTrue(announced.isEmpty(), "$announced")
        assertEquals(3, actions.peerActivity)
    }

    /** AC-41: `handoff` is refused as an unknown control, with or without
     *  arguments, before anything runs or is announced. */
    @Test
    fun `a handoff is refused as unknown and runs nothing`() {
        val reason = "unknown relayed control: handoff"
        assertEquals(CommandOutcome.Refused(reason), dispatch("handoff"))
        assertEquals(CommandOutcome.Refused(reason), dispatch("handoff", "x"))
        assertTrue(actions.applied.isEmpty() && actions.shown.isEmpty(), "${actions.applied}")
        assertEquals(0, actions.peerActivity, "a refused control isn't presence")
        assertTrue(announced.isEmpty(), "$announced")
    }

    /** AC-5 (verifier P3-3): a throw from any step around the command, not
     *  only the command, comes back as a refusal, and the next control runs. */
    @Test
    fun `a throw outside the command becomes a refusal`() {
        actions.throwing += "notePeerActivity"
        assertEquals(CommandOutcome.Refused("notePeerActivity failed"), dispatch("startShot", "1"))
        actions.throwing.clear()

        actions.throwing += "hasProfile" // unknownReference
        assertEquals(CommandOutcome.Refused("hasProfile failed"), dispatch("setActiveProfile", "p-1"))
        actions.throwing.clear()

        hostNameThrows = true
        assertEquals(CommandOutcome.Refused("hostName failed"), dispatch("tareScale"))
        hostNameThrows = false

        assertTrue(actions.applied.isEmpty(), "nothing ran: ${actions.applied}")
        assertTrue(announced.isEmpty(), "$announced")
        assertEquals(CommandOutcome.Accepted, dispatch("tareScale"), "the next control still runs")
        assertEquals(listOf("tareScale"), actions.applied.toList())
    }

    /** Validation D6: once the command ran, a failed announcement is logged
     *  and the outcome stays Accepted, so the remote keeps the change. */
    @Test
    fun `a failed announcement after the command ran is still accepted`() {
        announceThrows = true
        assertEquals(CommandOutcome.Accepted, dispatch("startShot", "1"))
        assertEquals(listOf("startShot"), actions.applied.toList(), "the command ran once")
        assertEquals(listOf(false), actions.startsTappedHere, "tapped on a remote")
        assertTrue(logged.any { "announcing it failed" in it }, "$logged")
        announceThrows = false
        assertEquals(CommandOutcome.Accepted, dispatch("tareScale"))
        assertEquals(listOf("Phone tared the scale"), announced.toList())
    }

    /** AC-27 (review 17): before the hub loaded its config, a relayed config
     *  edit is refused (the load would overwrite it after the reply); machine
     *  control still runs. */
    @Test
    fun `a config edit before the hub loaded its config is refused`() {
        actions.configLoaded = false
        assertEquals(CommandOutcome.Refused("Tablet is starting up"), dispatch("setQcGrind", "14.5"))
        assertTrue(actions.applied.isEmpty() && actions.shown.isEmpty())
        assertEquals(CommandOutcome.Accepted, dispatch("tareScale"))
        actions.configLoaded = true
        assertEquals(CommandOutcome.Accepted, dispatch("setQcGrind", "14.5"))
    }

    /** AC-43 (relay v4 R4): each of the seven read-only Quick Controls
     *  methods is refused as unknown, and nothing is applied or announced. */
    @Test
    fun readOnlyQcRefused() {
        for (method in listOf(
            "setQcSteamTime", "setQcSteamFlow", "setQcSteamTemp", "setQcHotWaterTemp",
            "setQcHotWaterVolume", "setQcFlushTime", "setQcFlushTemp",
        )) {
            assertEquals(CommandOutcome.Refused("unknown relayed control: $method"), dispatch(method, "30.0"))
        }
        assertTrue(actions.applied.isEmpty() && actions.shown.isEmpty(), "${actions.applied}")
        assertEquals(0, actions.peerActivity, "a refused control isn't presence")
        assertTrue(announced.isEmpty(), "$announced")
        assertEquals(CommandOutcome.Accepted, dispatch("setQcGrind", "14.5"), "grind is still relayed")
    }

    private companion object {
        const val LANE = "main-lane"
    }
}
