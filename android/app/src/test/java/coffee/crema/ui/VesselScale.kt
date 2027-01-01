package coffee.crema.ui

import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.Command
import coffee.crema.core.CoreOutput
import coffee.crema.core.NotificationSource
import coffee.crema.core.ScaleRole
import kotlinx.coroutines.flow.MutableStateFlow
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.test.assertEquals
import kotlin.test.assertNotNull

/** A Bookoo as the cup scale on [vm]'s core, for the container tests (#670). Nothing is on a radio. */
internal class VesselScale(private val vm: MainViewModel, private var clock: ULong = 0uL) {

    /** Each tare the app wrote, by the scale it went to. */
    val tares = java.util.concurrent.CopyOnWriteArrayList<ScaleRole>()

    init {
        assertNotNull(VmHarness.bridge(vm).connectScale("BOOKOO_SC", emptyList()))
        link(ScaleRole.Cup, ScaleBleManager.State.READY)
        val cup: suspend (ByteArray) -> Unit = { wrote(ScaleRole.Cup, it) }
        val dose: suspend (ByteArray) -> Boolean = { wrote(ScaleRole.Dose, it); true }
        record("writeScale", cup)
        record("writeDoseScale", dose)
    }

    /** [role]'s link state, as its manager has it. */
    fun link(role: ScaleRole, state: ScaleBleManager.State) = link(vm, role, state)

    companion object {
        /** Put [role]'s link in [state] at its manager. Not in the UI state: the VM writes that
         *  from the managers each time any link changes, so a value set there can be undone. */
        fun link(vm: MainViewModel, role: ScaleRole, state: ScaleBleManager.State) {
            val manager = MainViewModel::class.java.getDeclaredField(if (role == ScaleRole.Dose) "doseScale" else "scale")
                .apply { isAccessible = true }.get(vm)
            @Suppress("UNCHECKED_CAST")
            (ScaleBleManager::class.java.getDeclaredField("_state").apply { isAccessible = true }.get(manager) as MutableStateFlow<ScaleBleManager.State>)
                .value = state
        }
    }

    /** Put [writer] in the lane in place of the radio. */
    private fun record(field: String, writer: Any) =
        CoreLane::class.java.getDeclaredField(field).apply { isAccessible = true }.set(VmHarness.coreLane(vm), writer)

    private fun wrote(role: ScaleRole, data: ByteArray) {
        if (isTare(data.map(Byte::toInt))) tares += role
    }

    /** A Bookoo's tare is opcode 1 (and 7, tare and start); its settings queries may go out. */
    private fun isTare(data: List<Int>) = data[2] == 1 || data[2] == 7

    private fun packet(g: Double): ByteArray {
        val c = (abs(g) * 100).roundToInt()
        val p = ByteArray(20)
        intArrayOf(0x03, 0x0B, 0, 0, 0, 0, if (g < 0) 0x2D else 0x2B, c shr 16 and 0xFF, c shr 8 and 0xFF, c and 0xFF)
            .forEachIndexed { i, b -> p[i] = b.toByte() }
        p[19] = p.take(19).fold(0) { a, b -> a xor b.toInt() }.toByte()
        return p
    }

    /** [g] on the scale for 1.5 s at 10 Hz. A container never tares it. */
    fun hold(g: Double, role: ScaleRole = ScaleRole.Cup) {
        val source = if (role == ScaleRole.Dose) NotificationSource.DOSE_SCALE_WEIGHT else NotificationSource.SCALE_WEIGHT
        repeat(15) {
            clock += 100uL
            val out = VmHarness.bridge(vm).onNotification(source, packet(g), clock)
            val tares = coreJson.decodeFromString(CoreOutput.serializer(), out).commands.filterIsInstance<Command.WriteScale>()
                .map { w -> w.content.data.map { it.toInt() } }.filter(::isTare)
            assertEquals(emptyList(), tares, "a container never tares")
            VmHarness.deliverCoreOutput(vm, out)
        }
        VmHarness.settleCup(vm)
    }
}
