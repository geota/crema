package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.core.MilkProbeView
import coffee.crema.core.MilkStopPath
import coffee.crema.core.NotificationSource
import coffee.crema.settings.MilkStopStore
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Whether a milk probe may stop steam (#857, decision X57), over the real
 * core: it holds a target only after a yes, again after each DE1 connect, and
 * loses it at once when the yes is taken back.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class MilkStopVmTest {
    private var store = ViewModelStore()
    private val file get() = File(VmHarness.app().filesDir, MilkStopStore.FILE_NAME)

    @After fun tearDown() = VmHarness.end(store)

    private fun launch(): MainViewModel = VmHarness.build(store).also {
        VmHarness.awaitStartupLoaded(it)
        probe(it)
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

    /** A Decent Temp in cold milk, on a DE1 at rest that the app may stop. */
    private fun probe(vm: MainViewModel) {
        val noGroupHead = ByteArray(20).also { it[0] = 4; it[1] = 0x80.toByte(); it[2] = 0x38; it[3] = 0x1C }
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0)
        feed(vm, NotificationSource.DE1_MMR_READ, noGroupHead, 0)
        val bridge = VmHarness.bridge(vm)
        bridge.connectThermometer("AA:BB:CC:DD:EE:31", listOf("0001c155-5f7c-ce0b-3342-a58cf0def2d9"))
        bridge.thermometerSubscribed(0uL)
        for (t in 100..900 step 200) feed(vm, NotificationSource.THERMOMETER_NOTIFY, byteArrayOf((500 and 0xFF).toByte(), (500 shr 8).toByte()), t)
    }

    /** What the core holds now: its target, and who stops the next steam. */
    private fun core(vm: MainViewModel): Pair<Float?, MilkStopPath> {
        settle(vm)
        return coreJson.decodeFromString(MilkProbeView.serializer(), VmHarness.bridge(vm).milkProbeViewJson()).let { it.targetC to it.path }
    }
    private val off = null to MilkStopPath.Off

    @Suppress("UNCHECKED_CAST")
    private fun link(vm: MainViewModel, state: De1BleManager.State) {
        val ble = MainViewModel::class.java.declaredFields.single { it.type == De1BleManager::class.java }.apply { isAccessible = true }.get(vm)
        (De1BleManager::class.java.getDeclaredField("_state").apply { isAccessible = true }.get(ble) as MutableStateFlow<De1BleManager.State>).value = state
        VmHarness.idle()
        settle(vm)
    }

    @Test
    fun `no target before a yes, and none after it is taken back`() {
        val vm = launch()
        assertTrue(vm.ui.value.probeAsks)
        assertEquals(off, core(vm))
        vm.milkStop.stopAt(55f)
        assertEquals(off, core(vm), "a temperature isn't a yes")
        vm.milkStop.allow(true)
        assertFalse(vm.ui.value.probeAsks)
        assertEquals(55f to MilkStopPath.App, core(vm))
        vm.milkStop.stopAt(99f)
        assertEquals(75f to MilkStopPath.App, core(vm))
        vm.milkStop.allow(false)
        assertEquals(off, core(vm))
        assertFalse(vm.ui.value.probeAsks, "asked once")
    }

    @Test
    fun `the answer comes back after a relaunch, and into the core after each connect`() {
        val vm = launch()
        vm.milkStop.allow(true)
        vm.milkStop.stopAt(65f)
        VmHarness.idleUntil("saved") { "65" in file.takeIf { it.exists() }?.readText().orEmpty() }
        val again = relaunch()
        assertEquals(65f to MilkStopPath.App, core(again))
        // A connect resets the core.
        link(again, De1BleManager.State.CONNECTING)
        VmHarness.deliverCoreOutput(again, VmHarness.bridge(again).reset())
        assertNull(core(again).first, "control: the reset took it")
        link(again, De1BleManager.State.READY)
        assertEquals(65f, core(again).first)
        again.milkStop.allow(false)
        VmHarness.idleUntil("the no saved") { "false" in file.readText() }
        assertEquals(off, core(relaunch()))
    }

    @Test
    fun `anything but a clear yes is no answer`() {
        for (stored in listOf("nonsense", """{"stop":"perhaps"}""", """{"stop":1}""", "null", "")) {
            file.writeText(stored)
            val vm = relaunch()
            assertTrue(vm.ui.value.probeAsks, stored)
            assertEquals(off, core(vm), stored)
        }
        file.writeText("""{"stop":true,"atC":90}""")
        assertEquals(60f to MilkStopPath.App, core(relaunch()), "out of range")
    }

    @Test
    fun `a no that can't be saved takes the old yes with it, and no copy is kept`() {
        val store = MilkStopStore(VmHarness.app().filesDir)
        val yes = coffee.crema.settings.MilkStopAnswer(stop = true)
        VmHarness.onMain("two saves") { store.save { yes }; store.save { yes.copy(atC = 50f) } }
        assertFalse(File("${file.path}.bak").exists())
        VmHarness.onMain("a save that fails") { runCatching { store.save { error("disk full") } } }
        assertNull(VmHarness.onMain("load") { store.load() }.stop)
    }

    @Test
    fun `erase forgets the answer`() {
        val vm = launch()
        vm.milkStop.allow(true)
        VmHarness.idleUntil("saved") { file.exists() }
        val erased = vm.eraseAll()
        VmHarness.onMain("the erase finished") { erased.join() }
        settle(vm)
        probe(vm) // The next one that reads is asked about again.
        assertTrue(vm.ui.value.probeAsks)
        assertEquals(off, core(vm))
        assertNull(vm.ui.value.milkStop.answer.stop)
        assertFalse(file.exists())
    }

    /** Where Crema can't stop the steam: the hand brews' cue, once per steam. */
    @Test
    fun `Stop now gives the cue once`() {
        val vm = launch()
        fun say(status: String) {
            VmHarness.deliverCoreOutput(vm, """{"events":[{"type":"MilkProbe","content":{"view":{"status":"$status","path":"ObserveOnly","firmwarePending":false,"targetC":60.0}}}],"commands":[]}""")
            settle(vm)
        }
        val played = java.util.concurrent.CopyOnWriteArrayList<String>()
        VmHarness.guidedBrew(vm).onCueForTest = { played += it }
        fun cues() = played.toList()
        say("Armed")
        assertEquals(emptyList(), cues())
        say("StopNow")
        assertEquals(listOf("boundary"), cues())
        VmHarness.advance(1_000)
        say("StopNow")
        assertEquals(listOf("boundary"), cues())
    }

    @Test
    fun `no backup carries it`() {
        val vm = launch()
        vm.setMaxShotDuration(37f) // Something to back up.
        vm.milkStop.allow(true)
        VmHarness.idleUntil("saved") { file.exists() }
        val zip = java.util.zip.ZipInputStream(assertNotNull(VmHarness.backupBytes(vm)).inputStream())
        generateSequence { zip.nextEntry }.forEach { entry ->
            assertFalse("milkStop" in entry.name || "milkStop" in zip.readBytes().toString(Charsets.UTF_8), entry.name)
        }
    }
}
