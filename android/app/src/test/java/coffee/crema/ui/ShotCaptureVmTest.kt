package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.capture.ShotCaptureStore
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * Android's per-shot captures (#645, review-759): a shot that leaves the
 * history takes its capture, Erase all leaves none, and the retention keeps
 * the newest N captured shots plus pinned ones, never touching an orphan.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ShotCaptureVmTest {
    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun shot(id: String, at: Long, pinned: Boolean = false) =
        StoredShot(id = id, completedAtMs = at, durationMs = 28_000, brewMethod = "espresso", pinned = pinned)

    private fun vmWith(shots: List<StoredShot>): MainViewModel {
        val dir = VmHarness.app().filesDir
        File(dir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(emptyList(), emptyList(), null)))
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(shots) }
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the history settled") { VmHarness.library(vm).historySettled }
        return vm
    }

    private val captures get() = ShotCaptureStore(VmHarness.app())

    @Test
    fun `a deleted shot takes its capture`() {
        val vm = vmWith(listOf(shot("a", 1_000), shot("b", 2_000)))
        captures.write("a", "x\n"); captures.write("b", "y\n")
        vm.deleteShot("a")
        VmHarness.idleUntil("the delete landed") { "a" !in captures.ids() }
        assertEquals(setOf("b"), captures.ids())
    }

    @Test
    fun `erase all leaves no capture file`() {
        val vm = vmWith(listOf(shot("a", 1_000)))
        captures.write("a", "x\n")
        runBlocking { VmHarness.library(vm).eraseStoredData() }
        assertFalse(File(VmHarness.app().filesDir, ShotCaptureStore.DIR).exists())
    }

    @Test
    fun `retention keeps the newest N and pinned shots, never an orphan`() {
        val vm = vmWith(listOf(shot("old-pinned", 1_000, pinned = true), shot("old", 2_000), shot("mid", 3_000), shot("new", 4_000)))
        for (id in listOf("old-pinned", "old", "mid", "new", "orphan")) captures.write(id, "x\n")
        vm.setBleSessionsKeep(2)
        VmHarness.idle()
        runBlocking { VmHarness.library(vm).pruneShotCaptures() }
        assertEquals(setOf("old-pinned", "mid", "new", "orphan"), captures.ids())
        assertTrue("old" !in captures.ids())
    }

    /** Change this device's own UI state directly: the replay and mirror flags the gate reads. */
    private fun setUi(vm: MainViewModel, f: (MainUiState) -> MainUiState) {
        val field = MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }
        (field.get(vm) as UiStore).update(f)
    }

    /** A capture as the core's slice writes it: one JSON object per line. */
    private val slice = listOf(
        coffee.crema.ble.proxy.ReplayBleTransport.CaptureLine(t = 0L, dir = "in", src = "DE1_STATE", hex = "0401"),
        coffee.crema.ble.proxy.ReplayBleTransport.CaptureLine(t = 5L, dir = "in", src = "DE1_SHOT_SAMPLE", hex = "00a1b2c3"),
        coffee.crema.ble.proxy.ReplayBleTransport.CaptureLine(t = 9L, dir = "in", src = "DE1_SHOT_SAMPLE", hex = "00d4e5f6"),
    ).joinToString("\n", postfix = "\n") {
        coreJson.encodeToString(coffee.crema.ble.proxy.ReplayBleTransport.CaptureLine.serializer(), it)
    }

    @Test
    fun `a kept shot's capture is exactly the slice`() {
        val vm = vmWith(listOf(shot("a", 1_000)))
        VmHarness.library(vm).saveShotCapture("a", slice)
        VmHarness.idleUntil("the capture written") { "a" in captures.ids() }
        assertEquals(slice, captures.read("a"))
    }

    @Test
    fun `Off, a replay, a remote and a shot already gone keep nothing`() {
        val vm = vmWith(listOf(shot("a", 1_000)))
        val lib = VmHarness.library(vm)
        vm.setBleSessionsKeep(coffee.crema.ble.BleSessionRecorder.SESSIONS_OFF)
        VmHarness.idle()
        lib.saveShotCapture("a", slice)
        vm.setBleSessionsKeep(coffee.crema.ble.BleSessionRecorder.SESSIONS_ALL)
        setUi(vm) { it.copy(replayPrimary = true) }
        lib.saveShotCapture("a", slice)
        setUi(vm) { it.copy(replayPrimary = false, mirror = coffee.crema.settings.MirroredSettings(hubName = "Kitchen tablet")) }
        lib.saveShotCapture("a", slice)
        setUi(vm) { it.copy(mirror = null) }
        // Not in the history (deleted, or Erase all, before this write ran): no file.
        lib.saveShotCapture("gone", slice)
        VmHarness.idle()
        Thread.sleep(200)
        VmHarness.idle()
        assertEquals(emptySet(), captures.ids())
    }

    @Test
    fun `a kept capture replays through the replay transport as written`() {
        val vm = vmWith(listOf(shot("a", 1_000)))
        VmHarness.library(vm).saveShotCapture("a", slice)
        VmHarness.idleUntil("the capture written") { "a" in captures.ids() }
        val lines = coffee.crema.ble.proxy.ReplayBleTransport.parse(captures.read("a")!!)
        assertEquals(coffee.crema.ble.proxy.ReplayBleTransport.parse(slice), lines)
        val service = java.util.UUID.fromString("0000a000-0000-1000-8000-00805f9b34fb")
        val sample = java.util.UUID.fromString("0000a00d-0000-1000-8000-00805f9b34fb")
        val state = java.util.UUID.fromString("0000a00e-0000-1000-8000-00805f9b34fb")
        val got = runBlocking {
            val scope = kotlinx.coroutines.CoroutineScope(kotlinx.coroutines.SupervisorJob() + kotlinx.coroutines.Dispatchers.Default)
            try {
                val replay = coffee.crema.ble.proxy.ReplayBleTransport(lines, scope, "DE1", "DE1:REPLAY", { src ->
                    when (src) {
                        "DE1_STATE" -> service to state
                        "DE1_SHOT_SAMPLE" -> service to sample
                        else -> null
                    }
                }, speedup = 50.0)
                val device = kotlinx.coroutines.withTimeout(2_000) { replay.scan { it == "DE1" }.first() }.device
                val received = java.util.concurrent.CopyOnWriteArrayList<String>()
                val obs = scope.launch { replay.observe(device, service, sample).collect { received += coffee.crema.ble.proxy.Hex.encode(it.data) } }
                replay.connect(device)
                kotlinx.coroutines.withTimeout(2_000) { while (received.size < 2) kotlinx.coroutines.delay(10) }
                obs.cancel()
                received.toList()
            } finally {
                scope.cancel()
            }
        }
        assertEquals(listOf("00a1b2c3", "00d4e5f6"), got)
    }

    @Test
    fun `the captures zip goes straight into the picked file, one per captured shot, none dropped on a clash`() {
        // Two shots in the same second, one with no capture.
        val vm = vmWith(listOf(shot("a", 1_790_000_000_000), shot("b", 1_790_000_000_400), shot("c", 1_790_000_100_000)))
        captures.write("a", "a\n"); captures.write("b", "b\n")
        assertTrue(runBlocking { vm.hasShotCaptures() })
        val out = File(VmHarness.app().cacheDir, "captures.zip").apply { delete() }
        val before = vm.ui.value.userMessages.size
        vm.exportShotCaptures(android.net.Uri.fromFile(out))
        VmHarness.idleUntil("the export") { vm.ui.value.userMessages.size > before }
        assertEquals("Exported 2 replayable shot(s); skipped 1 without raw bytes", vm.ui.value.userMessages.last())
        val names = java.util.zip.ZipInputStream(out.inputStream()).use { z ->
            generateSequence { z.nextEntry }.map { it.name }.toList()
        }
        val stamp = captureEntryName(1_790_000_000_000).removeSuffix(".jsonl")
        assertEquals(setOf("$stamp.jsonl", "$stamp-2.jsonl"), names.toSet())
    }

    @Test
    fun `with no capture at all the picker never opens and it says why`() {
        val vm = vmWith(listOf(shot("a", 1_000)))
        assertFalse(runBlocking { vm.hasShotCaptures() })
        assertTrue(vm.ui.value.userMessages.last().startsWith("No replayable captures found"))
    }

    @Test
    fun `a duplicate name gets the next number`() {
        val taken = mutableSetOf<String>()
        assertEquals("x.jsonl", uniqueName("x.jsonl", taken))
        assertEquals("x-2.jsonl", uniqueName("x.jsonl", taken))
        assertEquals("x-3.jsonl", uniqueName("x.jsonl", taken))
    }
}
