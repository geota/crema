package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.NotificationSource
import coffee.crema.core.RunActionKind
import coffee.crema.core.ShotDisposition
import coffee.crema.history.Stage2Rule
import coffee.crema.history.isNativeRow
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * A Replace over rows the core wrote in its own shape: a recipe's captured
 * shot, from a real run on the stage-2 boot, through the real backup and
 * history.db.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ReplaceCoreRowsVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val viewModels = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() {
        AppBoot.enabledForTest = null
        VmHarness.end(viewModels)
    }

    private val shotStep =
        """{"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""
    private val shotDoc =
        """{"v":1,"id":"recipe:example-shot","name":"Example shot","steps":[$shotStep,${shotStep.replace("s_shot0000", "s_shot0001")}],"createdAt":1,"updatedAt":1}"""

    private fun captureOf(raw: String): UInt? = Json.parseToJsonElement(raw).jsonObject.getValue("events").jsonArray
        .single { it.jsonObject.getValue("type").jsonPrimitive.content == "ShotCompleted" }
        .jsonObject.getValue("content").jsonObject["recipe_capture"]
        ?.takeUnless { it == JsonNull }?.jsonPrimitive?.content?.toUInt()

    private fun session(): MainViewModel {
        VmHarness.boot = AppBootKind.Recipes
        val vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the boot") { VmHarness.library(vm).recipeRouteReadyNow }
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        return vm
    }

    /** A recipe's shot pulled on the machine and captured, its run then ended: the row's id. */
    private fun recipeShot(vm: MainViewModel): String {
        val core = VmHarness.bridge(vm)
        val t0 = SystemClock.elapsedRealtime().toULong()
        core.setWallClock(t0, System.currentTimeMillis().toULong())
        val held = VmHarness.ownState(vm).profiles.first().id
        vm.recipeRun.recipeDocJson = { id -> shotDoc.replace("profile:example", held).takeIf { id == "recipe:example-shot" } }
        assertTrue(VmHarness.onMain("arm") { vm.recipeRun.arm("recipe:example-shot") })
        assertTrue(VmHarness.onMain("start") { vm.recipeRun.act(RunActionKind.Start) })
        VmHarness.idleUntil("the core's shot start ran") { vm.live.value.eventLog.any { "weight stop is off for this shot" in it } }
        core.setCupDoseReading(18f, t0 + 1uL, System.currentTimeMillis().toULong())
        val at = SystemClock.elapsedRealtime().toULong() + 10uL
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), at)
        core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 3, 0x96.toByte()), at + 250uL)
        val done = core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), at + 12_000uL)
        val library = VmHarness.library(vm)
        library.captureCompletedShot(12_000L, 0f, null, null,
            now = System.currentTimeMillis(), shotId = "shot:example", disposition = ShotDisposition.Record, sampleCount = 1u,
            recipeCapture = assertNotNull(captureOf(done)))
        VmHarness.advance(12_100)
        VmHarness.idleUntil("the capture landed") {
            library.recipeDrainIdleForTest && library.recipeWorkForTest?.isCompleted != false && VmHarness.rows(vm).any { it.run != null }
        }
        vm.recipeRun.refresh()
        assertTrue(VmHarness.onMain("end") { vm.recipeRun.act(RunActionKind.End) }, "the run ends")
        val ended = VmHarness.ownState(vm).recipeRun.view
        assertTrue(ended == null || !runLive(ended), "ended: ${ended?.phase}")
        // The cup's checkpoint closes it in history, as the app's does.
        VmHarness.onMain("the cup's checkpoint") { library.recipeCheckpoint(60_000, System.currentTimeMillis()) }
        VmHarness.idle()
        return VmHarness.rows(vm).first { it.run != null }.id
    }

    private fun raw(vm: MainViewModel, id: String) = assertNotNull(VmHarness.library(vm).historyStoreForTest.truthRowJsonForTest(id), "the row is there")

    /** The row's note, and that history.db still holds it in the core's shape with its curve inline. */
    private fun coreNote(vm: MainViewModel, id: String): String? {
        val row = Json.parseToJsonElement(raw(vm, id)).jsonObject
        assertTrue(isNativeRow(row), "still in the core's shape")
        assertEquals(1, row.getValue("record").jsonObject.getValue("samples").jsonArray.size, "its curve inline")
        return row.getValue("metadata").jsonObject["notes"]?.jsonPrimitive?.content
    }

    @Test fun `Replace brings back the backup's note on a recipe's captured shot`() {
        val vm = session()
        val id = recipeShot(vm)
        val library = VmHarness.library(vm)
        fun write(text: String) {
            VmHarness.onMain("note") { library.updateShot(id, 0, text) }
            VmHarness.idleUntil("the note") { library.findShot(id)!!.notes.orEmpty() == text && coreNote(vm, id).orEmpty() == text }
        }
        write("In the backup")
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        write("Changed here")

        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        assertEquals("In the backup", coreNote(vm, id))
        assertEquals("In the backup", library.findShot(id)!!.notes)
        assertEquals(1, VmHarness.whole(vm, id).samples.size, "the shot opens with its curve")
    }

    /** A shot pulled on the recipe boot with no recipe is in the core's shape too. */
    private fun plainShot(vm: MainViewModel): String {
        val core = VmHarness.bridge(vm)
        val t0 = SystemClock.elapsedRealtime().toULong()
        core.setWallClock(t0, System.currentTimeMillis().toULong())
        val at = t0 + 10uL
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), at)
        core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 3, 0x96.toByte()), at + 250uL)
        val done = core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), at + 12_000uL)
        val library = VmHarness.library(vm)
        library.captureCompletedShot(12_000L, 0f, null, null,
            now = System.currentTimeMillis(), shotId = "shot:plain", disposition = ShotDisposition.Record, sampleCount = 1u,
            recipeCapture = captureOf(done))
        VmHarness.advance(12_100)
        VmHarness.idleUntil("the shot landed") { library.recipeDrainIdleForTest && VmHarness.rows(vm).isNotEmpty() }
        return VmHarness.rows(vm).single().id
    }

    @Test fun `a Replace with nothing changed finishes over a plain shot from the recipe boot`() {
        val vm = session()
        val id = plainShot(vm)
        VmHarness.library(vm).let { l -> VmHarness.onMain("note") { l.updateShot(id, 0, "Kept") } }
        VmHarness.idleUntil("the note") { coreNote(vm, id) == "Kept" }
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        assertEquals("Kept", coreNote(vm, id))
    }

    @Test fun `a Merge with nothing changed finishes over a recipe's shot`() {
        val vm = session()
        val id = recipeShot(vm)
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.MERGE)
        coreNote(vm, id)
    }
}
