package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.CalibrationPoint
import coffee.crema.core.CalibrationSource
import coffee.crema.core.Container
import coffee.crema.core.ContainerDraft
import coffee.crema.core.ContainerShape
import coffee.crema.core.MachineRequest
import coffee.crema.core.NotificationSource
import coffee.crema.core.SteamCalibrating
import coffee.crema.core.SteamMilkNote
import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.SteamMilkView
import coffee.crema.core.SteamNotSet
import coffee.crema.core.SteamTopUp
import coffee.crema.core.UsualScale
import coffee.crema.settings.SteamCalibrationStore
import java.io.File
import java.time.Duration
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSystemClock

/**
 * The steam calibration on the device that holds the DE1 (#848): kept per
 * serial across a relaunch, never for a DE1 whose serial reads 0, and gone
 * with Erase all data.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SteamMilkVmTest {
    private var store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun launch(): MainViewModel = VmHarness.build(store).also {
        VmHarness.awaitStartupLoaded(it)
        settle(it)
    }

    private fun relaunch(): MainViewModel {
        VmHarness.end(store)
        store = ViewModelStore()
        return launch()
    }

    private fun settle(vm: MainViewModel) {
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun feed(vm: MainViewModel, source: NotificationSource, data: ByteArray, atMs: Int) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, data, atMs.toULong()))
        settle(vm)
    }

    /** The DE1 answers a read of [register] (its address's low half): 4 bytes of length and address, the value (LE). */
    private fun mmr(vm: MainViewModel, register: Int, value: Int, atMs: Int = 0) {
        val reply = ByteArray(20).also {
            it[0] = 4
            it[1] = 0x80.toByte(); it[2] = (register shr 8).toByte(); it[3] = register.toByte()
            for (i in 0..3) it[4 + i] = (value shr (8 * i)).toByte()
        }
        feed(vm, NotificationSource.DE1_MMR_READ, reply, atMs)
    }

    private fun serial(vm: MainViewModel, serial: Int) = mmr(vm, 0x3830, serial)

    private fun steam(vm: MainViewModel, fromMs: Int) {
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), fromMs)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(5, 7), fromMs + 1_000)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), fromMs + 21_000)
    }

    private val point = CalibrationPoint(flowMlS = 1.2f, milkG = 150f, seconds = 36f, finishC = 60f, atMs = 7, source = CalibrationSource.Guided)
    private val file get() = File(VmHarness.app().filesDir, SteamCalibrationStore.FILE_NAME)
    /** The file as saved, or "" while there is none. The save swaps it in by
     *  rename without this read taking its lock, so a read in that gap finds
     *  no file: that is "not saved yet" to a caller that polls, not a failure. */
    private fun saved() = try {
        file.readText()
    } catch (_: java.io.FileNotFoundException) {
        ""
    }

    @Test
    fun `a point and a stop come back after a relaunch, for their own DE1 only`() {
        val vm = launch()
        serial(vm, SERIAL)
        assertNull(vm.steamMilk.addPoint(point))
        steam(vm, 1_000)
        assertNotNull(vm.ui.value.steamMilk.lastStop, "the stop was recorded")
        VmHarness.idleUntil("both saved") { "\"milkG\":150" in saved() && "steamingS" in saved() }

        val again = relaunch()
        assertEquals(emptyList(), again.ui.value.steamMilk.points, "no DE1 yet")
        serial(again, SERIAL)
        assertEquals(listOf(point), again.ui.value.steamMilk.points)
        assertTrue("steamingS" in again.bridgeForTest.steamCalibrationJson(), "its stop too")

        val other = relaunch()
        serial(other, SERIAL + 1)
        assertEquals(emptyList(), other.ui.value.steamMilk.points, "another DE1 starts with none")
    }

    @Test
    fun `a DE1 whose serial reads 0 is never saved`() {
        val vm = launch()
        serial(vm, 0)
        assertNull(vm.steamMilk.addPoint(point))
        steam(vm, 1_000)
        assertEquals(listOf(point), vm.ui.value.steamMilk.points, "it works for this link")
        // A save that is made holds nothing of it.
        assertFalse("\"0\"" in vm.bridgeForTest.steamCalibrationJson())
        assertFalse("milkG" in saved() || "steamingS" in saved())
        val again = relaunch()
        serial(again, 0)
        assertEquals(emptyList(), again.ui.value.steamMilk.points)
    }

    @Test
    fun `a removed point stays removed`() {
        val vm = launch()
        serial(vm, SERIAL)
        vm.steamMilk.addPoint(point)
        vm.steamMilk.addPoint(point.copy(atMs = 8, milkG = 200f, seconds = 48f))
        vm.steamMilk.removePoint(7)
        settle(vm)
        VmHarness.idleUntil("saved") { "200" in saved() && "\"milkG\":150" !in saved() }
        val again = relaunch()
        serial(again, SERIAL)
        assertEquals(listOf(8L), again.ui.value.steamMilk.points.map { it.atMs })
    }

    @Test
    fun `a point the core refuses comes back with its reason`() {
        val vm = launch()
        assertNotNull(vm.steamMilk.addPoint(point), "no DE1")
        serial(vm, SERIAL)
        for (i in 1..4) assertNull(vm.steamMilk.addPoint(point.copy(flowMlS = 0.5f + 0.3f * i, atMs = i.toLong())))
        assertTrue("four flows" in vm.steamMilk.addPoint(point.copy(flowMlS = 2.4f, atMs = 9))!!)
    }

    @Test
    fun `Erase all data forgets the calibration, in memory and on disk`() {
        val vm = launch()
        serial(vm, SERIAL)
        vm.steamMilk.addPoint(point)
        VmHarness.idleUntil("saved") { "\"milkG\":150" in saved() }
        val erased = vm.eraseAll()
        VmHarness.onMain("the erase finished") { erased.join() }
        settle(vm)
        assertEquals(emptyList(), vm.ui.value.steamMilk.points)
        assertFalse("milkG" in vm.bridgeForTest.steamCalibrationJson())
        assertFalse("milkG" in saved())
    }

    @Test
    fun `the view's time is kept in wall-clock time`() {
        val vm = launch()
        val view = SteamMilkView(status = SteamMilkStatus.Set, milkG = 142f, seconds = 34f, appliedS = 34f, appliedMilkG = 142f, appliedAtMs = android.os.SystemClock.elapsedRealtime() - 60_000)
        val json = coreJson.encodeToString(SteamMilkView.serializer(), view)
        val before = System.currentTimeMillis()
        VmHarness.deliverCoreOutput(vm, """{"events":[{"type":"SteamFromMilk","content":{"view":$json}}],"commands":[]}""")
        settle(vm)
        assertEquals(view, vm.ui.value.steamMilk.view)
        val ago = before - vm.ui.value.steamMilk.appliedAtWallMs!!
        assertTrue(ago in 55_000..61_000, "applied $ago ms ago")
    }

    @Test
    fun `a steam shows its card, then what it was and Top up`() {
        val vm = launch()
        serial(vm, SERIAL)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), 1_000)
        assertNull(vm.ui.value.steamMilk.view?.running)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(5, 7), 2_000)
        assertNotNull(vm.ui.value.steamMilk.view?.running, "the running card")
        assertNull(vm.ui.value.steamDone())
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), 22_000)
        assertNull(vm.ui.value.steamMilk.view?.running)
        assertEquals(SteamDone(20f, null, SteamTopUp.Offered), vm.ui.value.steamDone())
        vm.steamMilk.topUp()
        settle(vm)
        assertEquals(SteamTopUp.Waiting, vm.ui.value.steamDone()?.topUp, "the DE1 doesn't hold the 5 s yet")
    }

    @Test
    fun `the calibration timer is asked for while the sheet is open, and let go however it closes`() {
        val vm = launch()
        serial(vm, SERIAL)
        fun calibrating() = settle(vm).let { vm.ui.value.steamMilk.view?.calibrating }
        for (close in listOf(vm.steamMilk::closeCalibration, vm.steamMilk::eraseInMemory)) {
            vm.steamMilk.openCalibration()
            assertEquals(SteamCalibrating.Waiting, calibrating())
            assertTrue(vm.ui.value.steamMilk.sheetOpen)
            close()
            assertNull(calibrating())
            assertFalse(vm.ui.value.steamMilk.sheetOpen)
        }
    }

    /** A font-size change recreates the activity, and the sheet with it; the view model stays. */
    @Test
    fun `the open sheet's draft is kept outside the screen until it closes`() {
        val vm = launch()
        serial(vm, SERIAL)
        runBlocking { vm.coreTick() }
        vm.steamMilk.openCalibration()
        settle(vm)
        val opened = assertNotNull(vm.ui.value.steamMilk.draft)
        vm.steamMilk.editCalibration { it.copy(milkTyped = "150", finishC = 65f) }
        steam(vm, SystemClock.elapsedRealtime().toInt() + 1_000)
        assertEquals(opened.copy(milkTyped = "150", finishC = 65f, timeSteamedS = 20f), vm.ui.value.steamMilk.draft)
        // Asked for again, the open one stays.
        vm.steamMilk.openCalibration()
        settle(vm)
        assertEquals("150", vm.ui.value.steamMilk.draft?.milkTyped)
        vm.steamMilk.closeCalibration()
        vm.steamMilk.openCalibration()
        settle(vm)
        assertEquals(null to null, vm.ui.value.steamMilk.draft?.run { milkTyped to timeSteamedS }, "a new one starts empty")
    }

    @Test
    fun `the points shown are the connected DE1's, with no milk weighed`() {
        val vm = launch()
        serial(vm, SERIAL)
        vm.steamMilk.addPoint(point)
        fun shown() = settle(vm).let { vm.ui.value.steamMilk.points }
        assertEquals(listOf(point), shown())
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).reset())
        vm.steamMilk.onDe1Dropped()
        assertEquals(emptyList(), shown(), "no DE1")
        serial(vm, SERIAL + 1)
        assertEquals(emptyList(), shown(), "another DE1 has none")
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).reset())
        serial(vm, SERIAL)
        assertEquals(listOf(point), shown(), "its own are back")
    }

    @Test
    fun `a disconnect ends the calibration timer, and a sheet still open asks the next DE1 for it`() {
        val vm = launch()
        serial(vm, SERIAL)
        fun calibrating() = settle(vm).let { vm.ui.value.steamMilk.view?.calibrating }
        // The drop comes after the timer's routed call has had its turn on the lane.
        fun reset() = settle(vm).also { VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).reset()) }
        vm.steamMilk.openCalibration()
        reset()
        assertNull(calibrating())
        assertTrue(vm.ui.value.steamMilk.sheetOpen)
        vm.steamMilk.onDe1Ready()
        assertEquals(SteamCalibrating.Waiting, calibrating())
        // Closed, nothing is asked.
        vm.steamMilk.closeCalibration()
        reset()
        vm.steamMilk.onDe1Ready()
        assertNull(calibrating())
    }

    @Test
    fun `turned off, the core sets nothing, also after a relaunch`() {
        fun status(vm: MainViewModel) = coreJson.decodeFromString(SteamMilkView.serializer(), vm.bridgeForTest.steamFromMilkViewJson()).status
        val vm = launch()
        assertTrue(vm.ui.value.steamFromMilk && status(vm) != SteamMilkStatus.Off, "on by default")
        assertFalse(vm.ui.value.steamLearnFromStops)
        vm.setSteamFromMilk(false)
        vm.setSteamLearnFromStops(true)
        settle(vm)
        assertEquals(SteamMilkStatus.Off, status(vm))
        VmHarness.idleUntil("the switches saved") {
            val text = runCatching { File(VmHarness.app().filesDir, "prefs.json").readText() }.getOrDefault("")
            "\"steamFromMilk\":false" in text && "\"steamLearnFromStops\":true" in text
        }
        val again = relaunch()
        assertEquals(false to true, again.ui.value.steamFromMilk to again.ui.value.steamLearnFromStops)
        settle(again)
        assertEquals(SteamMilkStatus.Off, status(again))
        again.setSteamFromMilk(true)
        settle(again)
        assertTrue(status(again) != SteamMilkStatus.Off)
    }

    /** 142 g weighed in a milk jug, then my own Stop after 27 s of the DE1's 60; the learned times. */
    private fun learnedFromMyStop(learn: Boolean): List<Float> {
        val startedMs = System.currentTimeMillis()
        val vm = launch()
        vm.setSteamLearnFromStops(learn)
        vm.saveContainer(null, ContainerDraft("Small jug", 180f, 400f, ContainerShape.Jug, usualContents = "milk"))
        VmHarness.idleUntil("the jug") { vm.ui.value.containers.isNotEmpty() }
        serial(vm, SERIAL)
        assertNull(vm.steamMilk.addPoint(point))
        mmr(vm, 0x3828, 120) // 1.2 ml/s
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0)
        // The DE1 holds 148 °C and 60 s.
        feed(vm, NotificationSource.DE1_SHOT_SETTINGS, byteArrayOf(0, 148.toByte(), 60, 80, 108, 60, 36, 92, 0), 0)
        VesselScale(vm).run { hold(0.0); repeat(2) { hold(180.0) }; repeat(2) { hold(322.0) } }
        ShadowSystemClock.advanceBy(Duration.ofSeconds(8))
        runBlocking { vm.coreTick() }
        val now = SystemClock.elapsedRealtime().toInt()
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(5, 7), now)
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).requestMachineState(MachineRequest.IDLE))
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), now + 27_000)
        // The calibration sheet takes only a steam that ended since it opened.
        assertTrue(assertNotNull(vm.ui.value.steamMilk.lastStop).atMs > startedMs)
        return vm.ui.value.steamMilk.points.filter { it.source == CalibrationSource.Learned }.map { it.seconds }
    }

    @Test
    fun `with Learn from my stops on, my early stop adds its time`() = assertEquals(listOf(27f), learnedFromMyStop(true))

    @Test
    fun `with it off, my early stop adds nothing`() = assertEquals(emptyList(), learnedFromMyStop(false))

    @Test
    fun `Settings gets each flow's time for the newest milk, and counts each stop`() {
        val vm = launch()
        serial(vm, SERIAL)
        assertNull(vm.steamMilk.addPoint(point))
        assertNull(vm.steamMilk.addPoint(point.copy(flowMlS = 0.8f, milkG = 200f, seconds = 68f, atMs = 8)))
        settle(vm)
        // 200 g is the newest point's milk.
        assertEquals(listOf(1.2f to 48f, 0.8f to 68f), vm.ui.value.steamMilk.calibration.flows.map { it.flowMlS to it.seconds })
        steam(vm, 1_000)
        assertEquals(1u, vm.ui.value.steamMilk.calibration.stops)
    }

    @Test
    fun `the note names the jug, and a deleted one is just a jug`() {
        val vm = launch()
        val jug = Container(id = "container:jug", name = "Small jug", emptyG = 180f, shape = ContainerShape.Jug, usualScale = UsualScale.Any, createdAt = 1L, updatedAt = 1L)
        val note = SteamMilkNote(milkG = 412f, containerId = jug.id, notSet = SteamNotSet.OverCapacity)
        val state = vm.ui.value.copy(containers = rowViewOf(listOf(jug)), steamMilk = SteamMilkUi(SteamMilkView(status = SteamMilkStatus.OverCapacity, containerId = jug.id, note = note)))
        assertEquals("412 g is more than Small jug holds.", state.steamNote()?.reason("g"))
        assertEquals("Small jug", state.steamJug())
        assertEquals("412 g is more than the jug holds.", state.copy(containers = rowViewOf()).steamNote()?.reason("g"))
    }

    private companion object { const val SERIAL = 4242 }
}
