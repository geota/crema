package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.ScaleRole
import coffee.crema.settings.Setting
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The scale session's UI projection (MainViewModel breakup step 4): the
 * settings a scale echoes fill its controls and a reading that leaves one out
 * keeps the last value, the config channel folds in whatever each response
 * carries, and a disconnect clears the session back to the defaults.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ScaleSessionVmTest {
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun deliver(vm: MainViewModel, events: String) {
        VmHarness.deliverCoreOutput(vm, """{"events":[$events],"commands":[]}""")
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun reading(extra: String = "") =
        """{"type":"ScaleReading","content":{"weight":12.5,"flow":1.5$extra}}"""

    @Test
    fun `echoed settings fill the controls and a reading without them keeps the last value`() {
        val vm = build()
        deliver(vm, reading(""","device_volume":4,"device_standby":10,"device_battery":80,"device_flow":2.0"""))
        var s = vm.ui.value
        assertEquals(12.5f, vm.live.value.scaleWeightG)
        assertEquals(2.0f, vm.live.value.scaleFlowGPerS, "the scale's own flow when it reports one")
        assertEquals(4, s.scaleVolume)
        assertEquals(10, s.scaleStandbyMinutes)
        assertEquals(80, s.scaleBatteryPercent)
        assertTrue(Setting.SCALE_VOLUME in s.scaleEchoed && Setting.SCALE_STANDBY in s.scaleEchoed)

        deliver(vm, reading())
        s = vm.ui.value
        assertEquals(1.5f, vm.live.value.scaleFlowGPerS, "else the core's estimate")
        assertEquals(4, s.scaleVolume)
        assertEquals(10, s.scaleStandbyMinutes)
        assertEquals(null, s.scaleBatteryPercent, "the core keeps the battery itself: none is a scale on USB power")
    }

    @Test
    fun `the config channel folds in what each response carries`() {
        val vm = build()
        deliver(vm, """{"type":"ScaleConfig","content":{"role":"cup","anti_mistouch":true,"serial":"S1","firmware":"F1"}}""")
        deliver(vm, """{"type":"ScaleConfig","content":{"role":"cup","active_mode":2,"enabled_modes":3}}""")
        val s = vm.ui.value
        assertEquals(true, s.scaleAntiMistouch)
        assertEquals(2, s.scaleActiveMode)
        assertEquals("S1", s.scaleSerial)
        assertEquals("F1", s.scaleFirmware)
    }

    @Test
    fun `a firmware report re-reads the capabilities it gates`() {
        val vm = build()
        val bridge = VmHarness.bridge(vm)
        bridge.connectScale("BOOKOO_SC", emptyList())
        VmHarness.scaleController(vm).refreshScaleCapabilities("BOOKOO_SC")
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        // Before the serial reply: no auto-stop, no keep-awake clock.
        var caps = vm.ui.value.scaleCapabilities
        assertEquals(false, caps?.auto_stop)
        assertNull(caps?.heartbeat_interval_ms)

        // A Bookoo Mini's `03 0c` reply reporting firmware 1.4.3 (0x008f).
        val serial = intArrayOf(
            0x03, 0x0c, 0x00, 0x8f, 0x53, 0x4e, 0x32, 0x34, 0x30, 0x30, 0x64, 0x36, 0x36, 0x61,
            0x38, 0x39, 0x65, 0x37, 0x01, 0x00,
        ).map { it.toByte() }.toByteArray()
        serial[19] = serial.take(19).fold(0) { a, b -> a xor b.toInt() }.toByte()
        val out = bridge.onNotification(coffee.crema.core.NotificationSource.SCALE_COMMAND, serial, 1_000uL)
        VmHarness.deliverCoreOutput(vm, out)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        caps = vm.ui.value.scaleCapabilities
        assertEquals(true, caps?.auto_stop)
        assertEquals(60_000u, caps?.heartbeat_interval_ms)
        assertEquals(true, caps?.can_power_off)
        assertEquals("1.4.3", vm.ui.value.scaleFirmware)
    }

    /** A Bookoo `03 0c` serial reply for firmware [fw]. */
    private fun bookooSerial(fw: Int): ByteArray {
        val frame = ByteArray(20)
        frame[0] = 0x03; frame[1] = 0x0c
        frame[2] = (fw shr 8).toByte(); frame[3] = fw.toByte()
        "SN2400d66a89e7".toByteArray().copyInto(frame, 4)
        frame[19] = frame.take(19).fold(0) { a, b -> a xor b.toInt() }.toByte()
        return frame
    }

    @Test
    fun `an Ultra on firmware 4 sets auto-stop per mode, and shows what it set`() {
        val vm = build()
        val bridge = VmHarness.bridge(vm)
        bridge.connectScale("BOOKOO_SC", emptyList())
        val out = bridge.onNotification(coffee.crema.core.NotificationSource.SCALE_COMMAND, bookooSerial(403), 1_000uL)
        VmHarness.deliverCoreOutput(vm, out)
        VmHarness.scaleController(vm).refreshScaleCapabilities("BOOKOO_SC")
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        val caps = vm.ui.value.scaleCapabilities
        assertEquals(listOf(1, 2), caps?.auto_stop_targets?.map { it.id.toInt() })
        assertEquals(listOf("Flow rate", "Ratio"), caps?.auto_stop_targets?.map { it.name })
        // V4's conditions, filter removed included, in display order.
        assertEquals(listOf(0, 2, 1), caps?.auto_stop_modes?.map { it.id.toInt() })
        assertTrue(caps?.modes.orEmpty().isEmpty(), "no Flow / Timer / Auto selector on an Ultra")
        vm.setScaleAutoStopFor(2, 1)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(mapOf(2 to 1), vm.ui.value.scaleAutoStopFor)
        // An unknown target writes nothing and shows nothing.
        vm.setScaleAutoStopFor(5, 1)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(mapOf(2 to 1), vm.ui.value.scaleAutoStopFor)
    }

    /** A 20-byte Bookoo command reply starting with [head]. */
    private fun reply(vararg head: Int): ByteArray {
        val frame = ByteArray(20)
        head.forEachIndexed { i, b -> frame[i] = b.toByte() }
        frame[19] = frame.take(19).fold(0) { a, b -> a xor b.toInt() }.toByte()
        return frame
    }

    /** A VM with a Bookoo on firmware [fw] connected. */
    private fun bookoo(fw: Int): MainViewModel {
        val vm = build()
        VmHarness.bridge(vm).connectScale("BOOKOO_SC", emptyList())
        VmHarness.scaleController(vm).refreshScaleCapabilities("BOOKOO_SC")
        answer(vm, bookooSerial(fw))
        return vm
    }

    private fun answer(vm: MainViewModel, frame: ByteArray) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(coffee.crema.core.NotificationSource.SCALE_COMMAND, frame, 2_000uL))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    @Test
    fun `an Ultra on 4-0-5 shows its own auto-stop and the modes it offers`() {
        val vm = bookoo(405)
        assertEquals(listOf(0, 1, 2, 3), vm.ui.value.scaleCapabilities?.offered_modes?.options?.map { it.id.toInt() })
        assertNull(vm.ui.value.scaleCapabilities?.update_hint)
        assertNull(vm.ui.value.scaleOfferedModes, "nothing until the scale says")
        assertEquals(emptyMap(), vm.ui.value.scaleAutoStopFor)
        // Flow rate ends with everything removed, ratio with the filter.
        answer(vm, reply(0x03, 0x10, 0, 2, 2, 1))
        assertEquals(mapOf(1 to 1, 2 to 2), vm.ui.value.scaleAutoStopFor)
        assertTrue(Setting.SCALE_AUTO_STOP in vm.ui.value.scaleEchoed)
        answer(vm, reply(0x03, 0x0e, 0, 0b0101))
        assertEquals(setOf(0, 2), vm.ui.value.scaleOfferedModes)
        assertEquals(0, vm.ui.value.scaleActiveMode)
        // The rows follow the scale's answer, not the tap.
        vm.setScaleModeOffered(3, true)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(setOf(0, 2), vm.ui.value.scaleOfferedModes)
        answer(vm, reply(0x03, 0x0e, 0, 0b1101))
        assertEquals(setOf(0, 2, 3), vm.ui.value.scaleOfferedModes)
        vm.disconnectScale()
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertNull(vm.ui.value.scaleOfferedModes)
        assertEquals(emptyMap(), vm.ui.value.scaleAutoStopFor)
    }

    @Test
    fun `a Mini on 1-5-1 shows how it powers on`() {
        val vm = bookoo(151)
        assertEquals(listOf("Long press", "Short press"), vm.ui.value.scaleCapabilities?.power_on?.options?.map { it.name })
        assertNull(vm.ui.value.scalePowerOn, "nothing until the scale says")
        answer(vm, reply(0x03, 0x27, 0))
        assertEquals(0, vm.ui.value.scalePowerOn)
        vm.setScalePowerOn(1)
        answer(vm, reply(0x03, 0x27, 1))
        assertEquals(1, vm.ui.value.scalePowerOn)
        vm.disconnectScale()
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertNull(vm.ui.value.scalePowerOn)
    }

    private fun doseAnswer(vm: MainViewModel, frame: ByteArray) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(coffee.crema.core.NotificationSource.DOSE_SCALE_COMMAND, frame, 2_000uL))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    /** The dose scale's settings are its own: read, set and cleared apart from
     *  the brew scale's, and unknown until it says them. */
    @Test
    fun `each scale's settings are its own`() {
        val vm = bookoo(405)
        answer(vm, reply(0x03, 0x0e, 0, 0b0101))
        VmHarness.bridge(vm).connectDoseScale("BOOKOO_SC", emptyList())
        assertEquals(DoseScaleSettings(), vm.ui.value.doseScale.settings, "nothing until the scale says")
        val brew = vm.ui.value.scales.copy(doseScale = DoseScaleUi())

        doseAnswer(vm, bookooSerial(151))
        doseAnswer(vm, reply(0x03, 0x0e, 2, 0b1111))
        doseAnswer(vm, reply(0x03, 0x27, 0))
        var dose = vm.ui.value.doseScale
        assertEquals(listOf(0, 1, 2, 5), dose.caps?.modes?.map { it.id.toInt() })
        assertEquals(2, dose.caps?.mode_warning?.mode?.toInt())
        assertEquals(DoseScaleSettings(antiMistouch = false, activeMode = 2, powerOn = 0, firmware = "1.5.1"), dose.settings)
        deliver(vm, """{"type":"DoseScaleReading","content":{"weight":18.0,"steady":true,"device_volume":2,"device_standby":10}}""")
        deliver(vm, """{"type":"DoseScaleReading","content":{"weight":18.0,"steady":true}}""")
        assertEquals(2, vm.ui.value.doseScale.settings.volume)
        assertEquals(10, vm.ui.value.doseScale.settings.standbyMinutes)

        vm.setScaleVolume(9, ScaleRole.Dose)
        vm.setScaleStandbyMinutes(1, ScaleRole.Dose)
        vm.setScaleAntiMistouch(true, ScaleRole.Dose)
        vm.setScaleMode(5, ScaleRole.Dose)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        dose = vm.ui.value.doseScale
        assertEquals(3, dose.settings.volume, "within the scale's range")
        assertEquals(5, dose.settings.standbyMinutes)
        assertEquals(true, dose.settings.antiMistouch)
        assertEquals(5, dose.settings.activeMode)
        assertEquals(brew, vm.ui.value.scales.copy(doseScale = DoseScaleUi()), "the brew scale's state is untouched")

        answer(vm, reply(0x03, 0x0e, 1, 0b0111))
        assertEquals(dose, vm.ui.value.doseScale, "and the other way round")

        vm.disconnectDoseScale()
        VmHarness.idle()
        assertEquals(DoseScaleSettings(), vm.ui.value.doseScale.settings)
        assertNull(vm.ui.value.doseScale.caps)
        assertEquals(1, vm.ui.value.scaleActiveMode)
    }

    /** A Decent says it has buttons only by its first press. */
    @Test
    fun `a press on a Decent dose scale shows its buttons`() {
        val vm = build()
        val bridge = VmHarness.bridge(vm)
        bridge.connectDoseScale("Decent Scale", emptyList())
        val press = byteArrayOf(0x03, 0xAA.toByte(), 1, 1, 0, 0, 0)
        press[6] = press.take(6).fold(0) { a, b -> a xor b.toInt() }.toByte()
        VmHarness.deliverCoreOutput(vm, bridge.onNotification(coffee.crema.core.NotificationSource.DOSE_SCALE_WEIGHT, press, 2_000uL))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(coffee.crema.core.ButtonKind.OSquare, vm.ui.value.doseScale.caps?.buttons?.kind)
    }

    /** X109: each scale's switch reaches the core, for its own role only. */
    @Test
    fun `each scale goes off with the DE1 by its own switch`() {
        val vm = build()
        val bridge = VmHarness.bridge(vm)
        bridge.connectScale("Decent Scale", emptyList())
        bridge.connectDoseScale("Decent Scale", emptyList())
        val state = coffee.crema.core.NotificationSource.DE1_STATE
        val off = "[3,10,2,0,0,0,11]"
        var t = 2_000uL
        fun asleep(): Pair<Boolean, Boolean> {
            bridge.onNotification(state, byteArrayOf(2, 0), t)
            val out = bridge.onNotification(state, byteArrayOf(0, 0), t + 1_000uL).replace(" ", "")
            t += 10_000uL
            return ("\"WriteScale\",\"content\":{\"data\":$off" in out) to ("\"WriteDoseScale\",\"content\":{\"data\":$off" in out)
        }
        assertEquals(false to false, asleep())
        vm.setDoseScaleOffOnSleep(true)
        assertEquals(false to true, asleep())
        vm.setScaleOffOnSleep(true)
        vm.setDoseScaleOffOnSleep(false)
        assertEquals(true to false, asleep())
        assertEquals(true to false, vm.ui.value.scaleOffOnSleep to vm.ui.value.doseScaleOffOnSleep)
    }

    /** #1513: the row's choice is kept per kind of scale and reaches the core
     *  that runs the shot. */
    @Test
    fun `a shot switches the scale to the mode picked for its kind`() {
        val vm = bookoo(405)
        val row = vm.ui.value.scaleCapabilities!!.shot_timer!!
        assertEquals("Bookoo Ultra", row.scale)
        vm.setScaleTimerMode("Bookoo Mini", 1)
        vm.setScaleTimerMode(row.scale, 1)
        vm.setScaleTimerMode(row.scale, 2)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(listOf("Bookoo Mini" to 1, "Bookoo Ultra" to 2), vm.ui.value.scaleTimerModes.map { it.scale to it.mode.toInt() })
        val bridge = VmHarness.bridge(vm)
        val state = coffee.crema.core.NotificationSource.DE1_STATE
        bridge.onNotification(state, byteArrayOf(2, 0), 2_000uL)
        bridge.onNotification(state, byteArrayOf(4, 1), 3_000uL)
        val out = bridge.onNotification(coffee.crema.core.NotificationSource.SCALE_COMMAND, reply(0x03, 0x0e, 0, 0b1111), 3_060uL)
        assertTrue("[3,10,14,4,0,3]" in out.replace(" ", ""), out)
    }

    @Test
    fun `older firmware gets the update line and none of the new rows`() {
        for (fw in listOf(143, 404)) {
            val caps = bookoo(fw).ui.value.scaleCapabilities
            assertNull(caps?.power_on, "$fw")
            assertNull(caps?.offered_modes, "$fw")
            assertTrue(caps?.update_hint.orEmpty().endsWith("in the BOOKOO N app."), "$fw")
        }
    }

    @Test
    fun `a stale scale drops the weight, and a disconnect clears the session`() {
        val vm = build()
        deliver(vm, reading(""","device_volume":5,"device_battery":70"""))
        deliver(vm, """{"type":"ScaleStale"}""")
        assertNull(vm.live.value.scaleWeightG)

        deliver(vm, reading(""","device_volume":5,"device_battery":70"""))
        vm.disconnectScale()
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        val s = vm.ui.value
        assertNull(vm.live.value.scaleWeightG)
        assertNull(s.scaleBatteryPercent)
        assertEquals(DEFAULT_SCALE_VOLUME, s.scaleVolume)
        assertEquals(emptySet(), s.scaleEchoed)
    }
}
