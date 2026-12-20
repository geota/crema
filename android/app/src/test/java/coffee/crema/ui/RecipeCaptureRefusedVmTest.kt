package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.*
import coffee.crema.history.*
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.*
import org.junit.*
import org.junit.Assert.*
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

/**
 * A capture history refuses costs nothing but the recipe (#1187), on the real
 * core, store and view model: the shot is kept as a plain one, stop at weight
 * works, and a start finds nothing stuck.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeCaptureRefusedVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val stores = mutableListOf<ViewModelStore>()
    private val aside get() = File(VmHarness.app().filesDir, RecipeCaptureJournal.REFUSED_NAME)
    private val journal get() = File(VmHarness.app().filesDir, RecipeCaptureJournal.FILE_NAME)
    @Before fun open() = SafeFile.openAllForTest()
    @After fun close() { RecipeCaptureCut.refuseForTest = { null }; SafeFile.beforeRename = {}; stores.forEach { runCatching { VmHarness.end(it) } } }
    private fun run(vm: MainViewModel) = VmHarness.ownState(vm).recipeRun
    private fun session(): MainViewModel {
        VmHarness.boot = AppBootKind.Recipes
        val vm = VmHarness.build(ViewModelStore().also { stores += it })
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the boot") { run(vm).stopped || VmHarness.library(vm).recipeRouteReadyNow }
        VmHarness.appStart(vm)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0))
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0))
        VmHarness.bridge(vm).connectScale("BOOKOO_SC", emptyList())
        return vm
    }
    private val seen = mutableListOf<String>()
    private fun feed(vm: MainViewModel, s: NotificationSource, d: ByteArray) {
        val now = SystemClock.elapsedRealtime().toULong()
        VmHarness.bridge(vm).setWallClock(now, System.currentTimeMillis().toULong())
        val raw = VmHarness.bridge(vm).onNotification(s, d, now)
        val o = Json.parseToJsonElement(raw).jsonObject
        o["events"]?.jsonArray?.forEach { val t = it.jsonObject["type"].toString(); if ("ShotS" in t || "ShotC" in t || "Stop" in t) seen += t.trim('"') + (if ("Stop" in t) it.jsonObject["content"].toString().take(120) else "") }
        o["commands"]?.jsonArray?.forEach { if ("WriteScale" !in it.toString()) seen += "CMD " + it.toString().take(110) }
        VmHarness.deliverCoreOutput(vm, raw); VmHarness.drainCoreLane(vm); VmHarness.idle()
    }
    private fun packet(g: Double): ByteArray {
        val c = Math.round(g * 100).toInt(); val b = ByteArray(20)
        byteArrayOf(3, 0x0b, 0, 0, 0, 0, 0x2b, (c shr 16).toByte(), (c shr 8).toByte(), c.toByte()).copyInto(b)
        var x = 0; for (i in 0 until 19) x = x xor (b[i].toInt() and 0xff); b[19] = x.toByte(); return b
    }
    private val sample = byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 3, 0x96.toByte())
    private fun shot(vm: MainViewModel, seconds: Int, top: Double) {
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(4, 5))
        for (i in 1..seconds * 10) {
            VmHarness.advance(100)
            if (i % 2 == 0) feed(vm, NotificationSource.DE1_SHOT_SAMPLE, sample)
            feed(vm, NotificationSource.SCALE_WEIGHT, packet(if (i < 40) 0.0 else top * (i - 40) / (seconds * 10 - 40)))
        }
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0))
    }
    private fun settle(vm: MainViewModel, top: Double, ms: Int = 8000) {
        repeat(ms / 250) { VmHarness.advance(250); feed(vm, NotificationSource.SCALE_WEIGHT, packet(top)) }
        // The shot's end is handed over by now: wait out the recipe route's work on it.
        val library = VmHarness.library(vm)
        VmHarness.idleUntil("the recipe route's work") { library.recipeDrainIdleForTest && library.recipeWorkForTest?.isCompleted != false }
    }
    /** Wait until history shows [n] shots: the save runs on its own thread, and a busy machine takes its time. */
    private fun kept(vm: MainViewModel, n: Int, why: String = "") {
        VmHarness.idleUntil("$n shots in history $why") { VmHarness.rows(vm).size >= n }
        assertEquals(why, n, VmHarness.rows(vm).size)
    }
    private fun armed(vm: MainViewModel, p: String = VmHarness.ownState(vm).profiles.first().id, next: Boolean = true) {
        val doc = """{"v":1,"id":"recipe:example","name":"Example","steps":[{"id":"s_wait0000","kind":"wait","durationS":30,"advance":"manual"},{"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"$p","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}],"createdAt":1,"updatedAt":1}"""
        vm.recipeRun.recipeDocJson = { doc }
        assertTrue(VmHarness.onMain("arm") { vm.recipeRun.arm("recipe:example") })
        assertTrue(act(vm, RunActionKind.Start))
        if (next) assertTrue(act(vm, RunActionKind.Next))
    }
    private fun act(vm: MainViewModel, k: RunActionKind) = VmHarness.onMain("act $k") { vm.recipeRun.act(k) }
    private fun log(vm: MainViewModel) = VmHarness.log(vm)

    @Test fun `while every capture is refused, stop at weight works and each shot is kept as a plain one`() {
        val vm = session()
        vm.setStopOnWeight(true)
        vm.setCupValue(CupField.Yield, 36.0); VmHarness.settleCup(vm)
        armed(vm)
        seen.clear()
        RecipeCaptureCut.refuseForTest = { "Example refusal" }
        repeat(2) { n ->
            shot(vm, 14, 60.0); settle(vm, 60.0)
            assertTrue("shot $n stopped at its weight: $seen", seen.any { "StopTriggered" in it && "Weight" in it })
            seen.clear()
            settle(vm, 0.0, 1000)
            kept(vm, n + 1)
        }
        assertTrue(VmHarness.rows(vm).all { it.run == null })
        assertFalse(run(vm).stopped)
        assertFalse(VmHarness.library(vm).recipeLibraryBlockedForTest)
        assertEquals(emptyList<String>(), VmHarness.library(vm).recipeInboxKindsForTest)
        assertFalse(journal.exists())
        assertTrue(log(vm).any { "Recipe capture refused: Example refusal" in it })
        assertTrue(Json.parseToJsonElement(aside.readText()).jsonArray.any { "\"rows\":[{" in it.toString() })
    }

    /** What main left: a refused capture in the journal, its sequence
     * consumed, and the next shots in the inbox behind it. */
    private fun stuck(): MainViewModel {
        val vm = session()
        armed(vm)
        RecipeCaptureCut.refuseForTest = { error("Recipe capture blocked: Capture RPC sequence consumed without exact receipt") }
        repeat(2) { shot(vm, 12, 20.0); settle(vm, 20.0) }
        VmHarness.idleUntil("the stuck capture, and a shot in the inbox behind it") {
            journal.exists() && VmHarness.library(vm).recipeInboxKindsForTest.isNotEmpty()
        }
        assertEquals(0, VmHarness.rows(vm).size)
        assertTrue(journal.exists())
        assertTrue(VmHarness.library(vm).recipeInboxKindsForTest.isNotEmpty())
        VmHarness.end(stores.last())
        return vm
    }

    @Test fun `a start finds every shot a stuck capture held back, and takes recipes again`() {
        stuck()
        RecipeCaptureCut.refuseForTest = { null }
        val vm = session(); settle(vm, 0.0, 1000)
        kept(vm, 2)
        assertFalse(run(vm).stopped)
        assertFalse(journal.exists())
    }

    @Test fun `a start whose stuck capture is refused again keeps its shot without the recipe`() {
        stuck()
        var first = true
        RecipeCaptureCut.refuseForTest = { if (first) "Example refusal".also { first = false } else null }
        val vm = session(); settle(vm, 0.0, 1000)
        kept(vm, 2)
        assertFalse(run(vm).stopped)
        assertFalse(journal.exists())
        assertTrue(aside.exists())
        shot(vm, 12, 20.0); settle(vm, 20.0)
        kept(vm, 3)
    }

    /** The app dies at each step in turn: from then on nothing reaches the disk or the store. */
    @Test fun `a refused capture's shot is kept once, wherever the app is killed while it becomes a plain one`() {
        stuck()
        val files = VmHarness.app().filesDir
        val left = File(files.parentFile, "stuck-copy").also { it.deleteRecursively(); files.copyRecursively(it) }
        var at = 1
        while (true) {
            files.listFiles()?.forEach { it.deleteRecursively() }
            left.copyRecursively(files, true)
            var step = 0
            val dead = { if (++step >= at) throw java.io.IOException("Example kill at $at") }
            SafeFile.beforeRename = { dead() }
            RecipeCaptureCut.refuseForTest = { dead(); "Example refusal" }
            runCatching { session() }
            VmHarness.end(stores.last())
            val reached = step >= at
            SafeFile.beforeRename = {}
            RecipeCaptureCut.refuseForTest = { "Example refusal" }
            val vm = session(); settle(vm, 0.0, 1000)
            kept(vm, 2, "after a kill at step $at")
            assertEquals("each its own shot, at $at", 2, VmHarness.rows(vm).map { it.completedAtMs }.distinct().size)
            assertTrue("plain, at $at", VmHarness.rows(vm).all { it.run == null })
            assertFalse(run(vm).stopped)
            assertFalse(journal.exists())
            assertEquals("both captures are set aside once, at $at", 2, Json.parseToJsonElement(aside.readText()).jsonArray.count { "\"rows\":[{" in it.toString() })
            VmHarness.end(stores.last())
            if (!reached) break
            at++
        }
        left.deleteRecursively()
    }

    @Test fun `what the core answered reaches the app once, even when its save fails`() {
        val vm = session()
        armed(vm, next = false)
        val controller = VmHarness.library(vm)
        val answers = mutableListOf<JsonObject>()
        val app = controller.recipeAnswered
        controller.recipeAnswered = { answers += it; app(it) }
        val runId = run(vm).view!!.runId
        SafeFile.beforeRename = { if (it.name.startsWith(RecipeCaptureJournal.FILE_NAME)) throw java.io.IOException("Example write failure") }
        assertFalse(act(vm, RunActionKind.Next))
        assertEquals(1, answers.size)
        assertNotNull(answers.single()["output"])
        assertEquals("the screen follows the core", "s_shot0000", run(vm).view?.activeStep()?.id)
        SafeFile.beforeRename = {}
        val input = Json.parseToJsonElement("""{"kind":"action","action":{"runId":"$runId","stepId":"s_wait0000","action":"next"}}""").jsonObject
        val retried = VmHarness.onMain("the same action again") {
            controller.recipeHandInput("hand:$runId:s_wait0000:next", input, SystemClock.elapsedRealtime(), System.currentTimeMillis())
        }
        assertNull("a retry only saves", retried["output"])
        assertEquals(1, answers.size)
    }

    /** A Bookoo Ultra's serial reply: from this firmware on it takes the shot's dose. */
    private fun ultra(): ByteArray = ByteArray(20).also { b ->
        byteArrayOf(3, 0x0c, 1, 0x90.toByte()).copyInto(b)
        "SN0000000000ff".toByteArray().copyInto(b, 4)
        b[19] = b.take(19).fold(0) { x, v -> x xor v.toInt() }.toByte()
    }

    /** Closing the run ends this cup's one-off dose, and the scale gets the profile's again. */
    @Test fun `Mark done after a lost flow is saved, and the commands it answers with are passed on`() {
        val vm = session()
        feed(vm, NotificationSource.SCALE_COMMAND, ultra())
        armed(vm)
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(SystemClock.elapsedRealtime().toULong())) // prepares the shot step
        VmHarness.settleCup(vm)
        vm.setCupValue(CupField.Dose, 21.0); VmHarness.settleCup(vm)
        val run = run(vm).view!!
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(4, 5))
        VmHarness.advance(500)
        VmHarness.bridge(vm).reset()
        repeat(2) { feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0)) }
        VmHarness.onMain("the loss") { VmHarness.library(vm).recipeCheckpoint(SystemClock.elapsedRealtime(), System.currentTimeMillis()) }
        val before = VmHarness.rows(vm).size
        val answer = VmHarness.onMain("Mark done") {
            VmHarness.library(vm).recipeRunnerAction(run.runId!!, "s_shot0000", "markDone", SystemClock.elapsedRealtime(), System.currentTimeMillis())
        }
        val commands = answer.getValue("output").jsonObject.getValue("commands").jsonArray
        assertEquals("the dose goes back to the scale: $commands", 1, commands.count { "WriteScale" in it.toString() })
        assertFalse(journal.exists())
        kept(vm, before + 1)
        assertFalse(run(vm).stopped)
    }
}
