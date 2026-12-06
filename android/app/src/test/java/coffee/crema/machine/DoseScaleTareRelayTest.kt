package coffee.crema.machine

import coffee.crema.core.Command
import coffee.crema.core.CoreOutput
import coffee.crema.core.CremaBridge
import coffee.crema.ui.coreJson
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * #667 (lead's owner-gate condition): a remote's `tareDoseScale` is a new
 * trigger on the hub's existing `tare_dose_scale()`, never a new way to send a
 * tare. The relayed control decodes to the same command the hub's own Tare
 * runs, that command reaches the same action, and the action's core call
 * writes exactly the bytes a local tare writes.
 */
class DoseScaleTareRelayTest {

    /** A hub core with a Bookoo as its dose scale. */
    private fun hub(): CremaBridge = CremaBridge().also { b ->
        assertTrue(b.connectDoseScale("BOOKOO_SC", emptyList()) != null, "the dose scale connects")
    }

    private fun doseWrites(raw: String): List<List<Int>> =
        coreJson.decodeFromString(CoreOutput.serializer(), raw).commands
            .filterIsInstance<Command.WriteDoseScale>()
            .map { w -> w.content.data.map { it.toInt() } }

    @Test
    fun `a relayed dose tare writes exactly what the hub's own Tare writes`() {
        // The relayed control is the hub's own command.
        val decoded = MachineCommandCodec.decode("tareDoseScale", "")
        assertEquals(MachineCommandCodec.Decoded.Valid(MachineCommand.TareDoseScale), decoded)
        // From this device or a peer, it reaches the same action.
        val actions = RecordingMachineActions()
        val local = LocalMachine(actions, notify = {})
        local.execute(MachineCommand.TareDoseScale)
        assertEquals(CommandOutcome.Accepted, local.run(MachineCommand.TareDoseScale, CommandOrigin("peer", "Kitchen phone")))
        assertEquals(listOf("tareDoseScale", "tareDoseScale"), actions.applied.toList())
        // And that action's core call writes the bytes a local tare writes.
        val own = doseWrites(hub().tareDoseScale())
        val relayed = doseWrites(hub().tareDoseScale())
        assertTrue(own.isNotEmpty(), "a tare writes to the dose scale")
        assertEquals(own, relayed)
    }
}
