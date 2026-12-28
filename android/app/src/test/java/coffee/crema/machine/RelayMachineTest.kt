package coffee.crema.machine

import coffee.crema.ble.proxy.ControlReply
import coffee.crema.core.CupChanges
import coffee.crema.core.CupField
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertTrue

/** A remote's relay policy: Control is forwarded with nothing applied here,
 *  Config is shown, forwarded, and its echo settled with the outcome,
 *  whatever it is; LocalOnly is refused here, and nothing is ever resent. */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class RelayMachineTest {

    private val scheduler = TestCoroutineScheduler()
    private val actions = RecordingMachineActions()
    private val sent = CopyOnWriteArrayList<MachineCommandCodec.Wire>()
    private val notices = CopyOnWriteArrayList<String>()
    private var reply: ControlReply = ControlReply.Ok()
    private var machineState: String? = "Idle"
    private var viewOnly = false
    /** The hub's clock as this remote reads it; null before the hub sent a time. */
    private var hubNow: Long? = 123_456L
    private var shotOfRun: HubShot? = null

    /** Config edits shown, and how each one's echo settled. */
    private val shown = CopyOnWriteArrayList<MachineCommand.Config>()
    private val settled = CopyOnWriteArrayList<Pair<MachineCommand.Config, CommandOutcome>>()

    private val relay = RelayMachine(
        send = { method, args -> sent += MachineCommandCodec.Wire(method, args); reply },
        showConfig = { cmd -> shown += cmd; ConfigEcho { outcome -> settled += cmd to outcome } },
        machineStateName = { machineState },
        scope = CoroutineScope(StandardTestDispatcher(scheduler)),
        notify = { notices += it },
        log = {},
        viewOnly = { viewOnly },
        hubName = { "Kitchen tablet" },
        hubNowMs = { hubNow },
        shotOfRun = { shotOfRun },
    )

    /** The hub's recipe has this cup's values: they go by its run and step (#1494), shown as any dial. */
    @Test
    fun `a dial of the hub's recipe names its run and step`() {
        val sets = listOf(
            MachineCommand.AdjustCup(CupChanges(dose = 18.5f)) to "dose:185",
            MachineCommand.AdjustCup(CupChanges(yield = 40f)) to "yield:400",
            MachineCommand.AdjustCup(CupChanges(ratio = 2.25f)) to "ratio:225",
            MachineCommand.ResetCup(CupField.Dose) to "dose:reset",
            MachineCommand.ResetCup(CupField.Ratio) to "yield:reset",
            MachineCommand.ResetCup() to "reset",
        )
        shotOfRun = HubShot("run:r", "s_a")
        for ((cmd, value) in sets) {
            sent.clear()
            assertEquals(CommandOutcome.Accepted, run(cmd))
            assertEquals(listOf(MachineCommandCodec.Wire("setShotStep", "run:r,s_a,$value,123456")), sent.toList())
        }
        assertEquals(sets.map { it.first }, shown.toList())
        assertEquals(sets.map { it.first to CommandOutcome.Accepted }, settled.toList())
        shotOfRun = null
        run(sets.first().first)
        assertEquals("adjustCup", sent.last().method)
    }

    /** #1494: a hub that doesn't say which step it is (an older one) could take a change without its name for another recipe's. */
    @Test
    fun `a dial of a recipe the hub can't be told about is refused here`() {
        val dials = listOf(
            MachineCommand.AdjustCup(CupChanges(dose = 18.5f)), MachineCommand.AdjustCup(CupChanges(dose = 18.5f, yield = 40f)),
            MachineCommand.ResetCup(CupField.Dose), MachineCommand.ResetCup(),
        )
        val words = CommandOutcome.Refused("Change this cup on the recipe\u2019s card")
        for (shot in listOf(HubShot("run:r", null), HubShot(null, "s_a"))) {
            shotOfRun = shot
            for (cmd in dials) assertEquals(words, run(cmd), "$cmd of $shot")
        }
        shotOfRun = HubShot("run:r", "s_a")
        // It has no temperature to name, and nothing has one without the hub's clock.
        assertEquals(words, run(MachineCommand.ResetCup(CupField.BrewTemp)))
        hubNow = null
        assertEquals(words, run(dials.first()))
        assertTrue(sent.isEmpty() && shown.isEmpty(), "sent $sent, shown $shown")
        // Another setting is no part of it.
        assertEquals(CommandOutcome.Accepted, run(MachineCommand.SetAutoTare(true)))
    }

    /** Run [cmd] through the relay to completion and return its outcome. */
    private fun run(cmd: MachineCommand): CommandOutcome {
        var outcome: CommandOutcome? = null
        relay.execute(cmd) { outcome = it }
        scheduler.advanceUntilIdle()
        return checkNotNull(outcome) { "no outcome for $cmd" }
    }

    @Test
    fun `a control is forwarded and nothing is applied here`() {
        assertEquals(CommandOutcome.Accepted, run(MachineCommand.StartShot))
        assertEquals(listOf(MachineCommandCodec.Wire("startShot", "123456")), sent.toList(), "it says when it was tapped, on the hub's clock")
        assertTrue(actions.applied.isEmpty() && shown.isEmpty(), "applied ${actions.applied}, shown $shown")
        assertTrue(notices.isEmpty(), "$notices")
    }

    /** X61: a start is stamped with the hub's clock as it is tapped, not when
     *  it is sent; with no reading of that clock, nothing is sent. */
    @Test
    fun `a start says when it was tapped on the hub's clock`() {
        val outcomes = mutableListOf<CommandOutcome>()
        relay.execute(MachineCommand.StartSteam) { outcomes += it }
        hubNow = 999_999L // the send waits: the tap was made before
        scheduler.advanceUntilIdle()
        assertEquals(listOf(MachineCommandCodec.Wire("machineState", "STEAM,123456")), sent.toList())

        hubNow = null
        relay.execute(MachineCommand.StartHotWater) { outcomes += it }
        scheduler.advanceUntilIdle()
        assertEquals(1, sent.size, "nothing sent without the hub's clock")
        assertEquals(CommandOutcome.Refused(RelayMachine.UNREACHABLE), outcomes.last())
        // Every other control goes as before.
        relay.execute(MachineCommand.StartFlush) { outcomes += it }
        scheduler.advanceUntilIdle()
        assertEquals(MachineCommandCodec.Wire("machineState", "FLUSH"), sent.last())
    }

    /** F6: the hub answers a bag pick with the core's selection, so the
     *  remote that picked shows it; any other reply is a plain accept. */
    @Test
    fun `a bag pick's reply carries the hub's selection`() {
        val selection = coffee.crema.core.BagSelection(
            change = coffee.crema.core.SelectionChange(grind = coffee.crema.core.SetTo("18")),
            undo = coffee.crema.core.SelectionChange(grind = coffee.crema.core.SetTo("15")),
            changed = true,
            message = "Bag b: Niche Zero at 18",
        )
        reply = ControlReply.Ok(MachineCommandCodec.encodeReply(CommandOutcome.BagPicked(selection)))
        assertEquals(CommandOutcome.BagPicked(selection), run(MachineCommand.SetActiveBean("bean-1")))
        assertEquals(CommandOutcome.Accepted, run(MachineCommand.SetGrind("14")), "a result with another command is a plain accept")
        reply = ControlReply.Ok("not json")
        assertEquals(CommandOutcome.Accepted, run(MachineCommand.SetActiveBean("bean-1")), "an unreadable result is still accepted")
        assertTrue(notices.isEmpty(), "$notices")
    }

    @Test
    fun `a refused control shows the primary's reason`() {
        reply = ControlReply.Err("A shot is already starting")
        assertEquals(CommandOutcome.Refused("A shot is already starting"), run(MachineCommand.StartShot))
        assertEquals(listOf("A shot is already starting"), notices.toList())

        reply = ControlReply.Err("not authorized")
        run(MachineCommand.TareScale)
        assertEquals(RelayMachine.viewOnly("Kitchen tablet"), notices.last())
    }

    @Test
    fun `a config edit is shown at once and settles when accepted`() {
        val edit = MachineCommand.SetGrind("14.5")
        relay.execute(edit)
        assertEquals(listOf<MachineCommand.Config>(edit), shown.toList(), "shown before the round trip")
        assertTrue(settled.isEmpty(), "not settled before the answer")
        scheduler.advanceUntilIdle()
        assertEquals(listOf(MachineCommandCodec.Wire("setQcGrind", "14.5")), sent.toList())
        assertEquals(listOf<Pair<MachineCommand.Config, CommandOutcome>>(edit to CommandOutcome.Accepted), settled.toList())
        assertTrue(actions.applied.isEmpty() && actions.shown.isEmpty(), "a remote never shows or commits own values: ${actions.applied}")
    }

    @Test
    fun `a refused config edit settles as refused`() {
        reply = ControlReply.Err("That profile isn’t on Tablet")
        val edit = MachineCommand.SetActiveProfile("p-2")
        assertEquals(CommandOutcome.Refused("That profile isn’t on Tablet"), run(edit))
        assertEquals(listOf<Pair<MachineCommand.Config, CommandOutcome>>(edit to CommandOutcome.Refused("That profile isn’t on Tablet")), settled.toList())
        assertEquals(listOf("That profile isn’t on Tablet — change reverted"), notices.toList())
    }

    @Test
    fun `a config edit that never left settles as unreachable`() {
        reply = ControlReply.NotSent("Timed out waiting for 5000 ms")
        val edit = MachineCommand.SetAutoTare(true)
        assertEquals(CommandOutcome.Refused(RelayMachine.UNREACHABLE), run(edit))
        assertEquals(listOf<Pair<MachineCommand.Config, CommandOutcome>>(edit to CommandOutcome.Refused(RelayMachine.UNREACHABLE)), settled.toList())
        assertEquals(listOf("${RelayMachine.UNREACHABLE} — change reverted"), notices.toList())
    }

    @Test
    fun `an unanswered config edit settles as unknown, is said to be uncertain, and not resent`() {
        reply = ControlReply.NoReply("Proxy session ended before a reply")
        val edit = MachineCommand.SetStopOnWeight(false)
        assertIs<CommandOutcome.Unknown>(run(edit))
        assertIs<CommandOutcome.Unknown>(settled.single().second, "the echo keeps it, as unconfirmed")
        assertEquals(listOf(RelayMachine.UNKNOWN_CONFIG), notices.toList())
        assertEquals(1, sent.size, "never resent")
    }

    @Test
    fun `an unanswered control may have run and is not resent`() {
        reply = ControlReply.NoReply("Timed out waiting for 5000 ms")
        assertIs<CommandOutcome.Unknown>(run(MachineCommand.StartShot))
        assertEquals(listOf(RelayMachine.UNKNOWN_CONTROL), notices.toList())
        assertTrue("may not have been applied" in notices.single())
        assertEquals(1, sent.size, "never resent")
    }

    @Test
    fun `a local-only command is refused on a mirror`() {
        assertEquals(CommandOutcome.Refused(RelayMachine.NOT_ON_MIRROR), run(MachineCommand.RawEspresso))
        assertTrue(sent.isEmpty() && actions.applied.isEmpty())
        assertEquals(listOf(RelayMachine.NOT_ON_MIRROR), notices.toList())
    }

    @Test
    fun `wake is sent only while this mirror shows the machine asleep`() {
        machineState = "Idle"
        assertIs<CommandOutcome.Refused>(run(MachineCommand.Wake))
        assertTrue(sent.isEmpty(), "there is nothing to wake")

        machineState = "Sleep"
        assertEquals(CommandOutcome.Accepted, run(MachineCommand.Wake))
        assertEquals(listOf(MachineCommandCodec.Wire("wake", "")), sent.toList())
    }

    /** AC-23: a view-only remote sends nothing at all, Stop included. */
    @Test
    fun `a view-only remote sends nothing`() {
        viewOnly = true
        for (cmd in listOf(MachineCommand.Stop, MachineCommand.StartShot, MachineCommand.SetGrind("14"), MachineCommand.SetStopOnWeight(true))) {
            assertEquals(CommandOutcome.Refused(RelayMachine.viewOnly("Kitchen tablet")), run(cmd))
        }
        assertTrue(sent.isEmpty() && shown.isEmpty(), "sent $sent, shown $shown")
        assertTrue(notices.all { it == "View only — Kitchen tablet hasn’t allowed changes from this device" }, "$notices")
    }

    /** AC-15 / AC-35: a machine setting is read-only on a remote. */
    @Test
    fun `a quick controls machine setting is refused here and nothing is sent`() {
        for (field in QcField.entries) {
            assertEquals(CommandOutcome.Refused("Change on Kitchen tablet"), run(MachineCommand.SetQc(field, 1f)), "$field")
        }
        assertTrue(sent.isEmpty() && shown.isEmpty(), "sent $sent, shown $shown")
        assertEquals(CommandOutcome.Accepted, run(MachineCommand.SetGrind("14")), "grind is a shot dial")
        assertEquals(listOf(MachineCommandCodec.Wire("setQcGrind", "14")), sent.toList())
    }

    @Test
    fun `stop is always sent`() {
        for (state in listOf("Sleep", "Idle", "Espresso", null)) {
            machineState = state
            assertEquals(CommandOutcome.Accepted, run(MachineCommand.Stop))
        }
        assertEquals(4, sent.size)
    }
}
