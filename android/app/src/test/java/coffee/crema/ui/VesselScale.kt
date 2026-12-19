package coffee.crema.ui

import coffee.crema.core.Command
import coffee.crema.core.CoreOutput
import coffee.crema.core.NotificationSource
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.test.assertEquals
import kotlin.test.assertNotNull

/** A Bookoo as the cup scale on [vm]'s core, for the container tests (#670). Nothing is on a radio. */
internal class VesselScale(private val vm: MainViewModel) {
    private var clock = 0uL

    init {
        assertNotNull(VmHarness.bridge(vm).connectScale("BOOKOO_SC", emptyList()))
    }

    private fun packet(g: Double): ByteArray {
        val c = (abs(g) * 100).roundToInt()
        val p = ByteArray(20)
        intArrayOf(0x03, 0x0B, 0, 0, 0, 0, if (g < 0) 0x2D else 0x2B, c shr 16 and 0xFF, c shr 8 and 0xFF, c and 0xFF)
            .forEachIndexed { i, b -> p[i] = b.toByte() }
        p[19] = p.take(19).fold(0) { a, b -> a xor b.toInt() }.toByte()
        return p
    }

    /** [g] on the scale for 1.5 s at 10 Hz. A container never tares it. */
    fun hold(g: Double) {
        repeat(15) {
            clock += 100uL
            val out = VmHarness.bridge(vm).onNotification(NotificationSource.SCALE_WEIGHT, packet(g), clock)
            // A Bookoo's tare is opcode 1 (and 7, tare and start); its settings queries may go out.
            val tares = coreJson.decodeFromString(CoreOutput.serializer(), out).commands.filterIsInstance<Command.WriteScale>()
                .map { w -> w.content.data.map { it.toInt() } }.filter { it[2] == 1 || it[2] == 7 }
            assertEquals(emptyList(), tares, "a container never tares")
            VmHarness.deliverCoreOutput(vm, out)
        }
        VmHarness.settleCup(vm)
    }
}
