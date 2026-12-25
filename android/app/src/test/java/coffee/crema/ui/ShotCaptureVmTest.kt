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
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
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
        val vm = vmWith(listOf(shot("a", 1_000), shot("b", 2_000)))
        val lib = VmHarness.library(vm)
        vm.setBleSessionsKeep(coffee.crema.ble.BleSessionRecorder.SESSIONS_OFF)
        VmHarness.idle()
        lib.saveShotCapture("a", slice)
        vm.setBleSessionsKeep(coffee.crema.ble.BleSessionRecorder.SESSIONS_ALL)
        setUi(vm) { it.copy(multiDevice = it.multiDevice.copy(replayPrimary = true)) }
        lib.saveShotCapture("a", slice)
        setUi(vm) { it.copy(multiDevice = it.multiDevice.copy(replayPrimary = false), mirror = coffee.crema.settings.MirroredSettings(hubName = "Kitchen tablet")) }
        lib.saveShotCapture("a", slice)
        setUi(vm) { it.copy(mirror = null) }
        // Not in the history (deleted, or Erase all, before this write ran): no file.
        lib.saveShotCapture("gone", slice)
        // One that is kept, after them: its capture on disk says every one before it has been decided.
        lib.saveShotCapture("b", slice)
        VmHarness.idleUntil("the kept capture written") { "b" in captures.ids() }
        assertEquals(setOf("b"), captures.ids())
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

    // ── The shot-context line (#872) ─────────────────────────────────────

    private fun sampleIn(frame: Int): ByteArray = intArrayOf(
        0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00,
        0x60, 0x40, frame, 0x96,
    ).map { it.toByte() }.toByteArray()

    private fun apply(vm: MainViewModel, raw: String) {
        VmHarness.deliverCoreOutput(vm, raw)
        VmHarness.idle()
    }

    /** A 12 s pour, then Idle: a recorded shot. Its bytes are stamped in the
     *  12.5 s before the clock's now, so they fall inside the slice the shell
     *  takes (shot start minus its 15 s lead, to now). */
    private fun pour(vm: MainViewModel) {
        val bridge = VmHarness.bridge(vm)
        org.robolectric.shadows.ShadowSystemClock.advanceBy(java.time.Duration.ofSeconds(30))
        val base = android.os.SystemClock.elapsedRealtime() - 12_500
        apply(vm, bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(4, 5), base.toULong()))
        for (i in 1..48) {
            apply(vm, bridge.onNotification(coffee.crema.core.NotificationSource.DE1_SHOT_SAMPLE, sampleIn(listOf(0, 2, 2, 3)[minOf(i - 1, 3)]), (base + 250 * i).toULong()))
        }
        apply(vm, bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(2, 0), (base + 250 * 49).toULong()))
    }

    @Test
    fun `a recorded shot's capture ends with the core's context line, which the replay reads and folds`() {
        val grinder = coffee.crema.core.Grinder(id = "grinder:test", name = "Test Grinder 64", scale = coffee.crema.core.GrindScale(0f, 30f, 0.5f, ""), updatedAt = 1L)
        val bag = coffee.crema.beans.newBean("House Blend", null, 6, "2026-11-20", 0L).copy(id = "bean:house", remaining = 200f, bagSize = 250f, updatedAt = 1L)
        val dir = VmHarness.app().filesDir
        File(dir, "beanLibrary.json").writeText(
            coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(listOf(bag), emptyList(), bag.id, grinders = listOf(grinder), activeGrinderId = grinder.id)),
        )
        // As the app starts: the shot goes through the recipe route's queue.
        VmHarness.boot = AppBootKind.Recipes
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the history settled") { VmHarness.library(vm).historySettled }
        VmHarness.idleUntil("the boot") { VmHarness.library(vm).recipeRouteReadyNow }
        pour(vm)
        VmHarness.idleUntil("the shot recorded", 5_000) { VmHarness.rows(vm).isNotEmpty() }
        val id = VmHarness.rows(vm).single().id
        VmHarness.idleUntil("the capture written", 5_000) { id in captures.ids() }
        val body = captures.read(id)!!
        val last = body.trimEnd('\n').lineSequence().last()
        val entry = coreJson.parseToJsonElement(last).jsonObject
        assertEquals("META", entry["src"]!!.jsonPrimitive.content)
        val meta = entry["meta"]!!.jsonObject
        assertEquals("House Blend", meta["bean"]!!.jsonObject["name"]!!.jsonPrimitive.content)
        assertEquals("Test Grinder 64", meta["grinderModel"]!!.jsonPrimitive.content)
        assertEquals(vm.ui.value.stopOnWeight, meta["stopOnWeight"]!!.jsonPrimitive.content.toBoolean())
        // The replay transport reads the whole capture, the context line included.
        val lines = coffee.crema.ble.proxy.ReplayBleTransport.parse(body)
        assertEquals("META", lines.last().src)
        // And the core folds every META line onto one view, the context's on top.
        val metas = body.lineSequence().filter { it.isNotBlank() }
            .map { coreJson.parseToJsonElement(it).jsonObject }
            .filter { it["src"]?.jsonPrimitive?.content == "META" }
            .mapNotNull { it["meta"] }
            .toList()
        val folded = coreJson.decodeFromString(
            coffee.crema.core.ReplayMeta.serializer(),
            coffee.crema.core.foldReplayMetaJsonl(kotlinx.serialization.json.JsonArray(metas).toString()),
        )
        assertEquals("House Blend", folded.bean?.name)
        assertEquals("Test Grinder 64", folded.grinderModel)
    }

    @Test
    fun `the at-start context reads the profile, the resolved cup and the switches`() {
        val vm = vmWith(listOf(shot("a", 1_000)))
        val ctx = shotStartContextOf(vm.ui.value)
        assertEquals(vm.ui.value.activeProfile()?.name, ctx.profileName)
        assertEquals(vm.ui.value.resolvedCup?.yieldG?.value?.toDouble(), ctx.yieldTarget)
        assertEquals(vm.ui.value.autoTare, ctx.autoTare)
        assertEquals(vm.ui.value.stopOnWeight, ctx.stopOnWeight)
    }

    @Test
    fun `a duplicate name gets the next number`() {
        val taken = mutableSetOf<String>()
        assertEquals("x.jsonl", uniqueName("x.jsonl", taken))
        assertEquals("x-2.jsonl", uniqueName("x.jsonl", taken))
        assertEquals("x-3.jsonl", uniqueName("x.jsonl", taken))
    }
}
