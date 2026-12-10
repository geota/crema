package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.LibraryStore
import coffee.crema.beans.newBean
import coffee.crema.core.NotificationSource
import coffee.crema.core.ShotDisposition
import coffee.crema.history.RecipeCaptureJournal
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.io.IOException
import kotlin.test.assertEquals
import kotlin.test.assertFails
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** Actual VM/controller, synthetic native notifications only; no device or command dispatch. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeCaptureVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val viewModels = ViewModelStore()
    private val bagId = "bean:example"
    @Before fun open() = SafeFile.openAllForTest()
    @After fun close() {
        SafeFile.beforeRename = {}
        VmHarness.end(viewModels)
    }

    private fun obj(raw: String) = Json.parseToJsonElement(raw).jsonObject
    private fun remaining(vm: MainViewModel) = VmHarness.ownState(vm).beans.single().remaining
    private fun waitWork(controller: LibraryController) = VmHarness.idleUntil("recipe controller work") {
        controller.recipeWorkForTest?.isCompleted == true
    }

    private fun setup(stepCount: Int = 2): MainViewModel {
        val bean = newBean("Example bag", null, null, null, 1).copy(id = bagId, remaining = 40f, bagSize = 40f)
        File(VmHarness.app().filesDir, LibraryStore.FILE_NAME).writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(beans = listOf(bean), activeBeanId = bagId)))
        val vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        core.setWallClock(0uL, 100_000uL)
        VmHarness.onMain("enable explicit recipe test route") { controller.enableRecipeTestRoute() }
        val store = LibraryStore(VmHarness.app(), coreJson)
        val stale = VmHarness.onMain("pre-arm ordinary snapshot") { store.loadSnapshot() }
        val steps = (0 until stepCount).joinToString(",") { i ->
            """{"id":"s_shot000$i","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""
        }
        VmHarness.onMain("arm through actual controller") {
            controller.armRecipeForTest({ facts ->
                """{"facts":$facts,"at":{"monoMs":0,"wallMs":100000},"recipe":{"v":1,"id":"recipe:example","name":"Example drink","steps":[$steps],"createdAt":1,"updatedAt":1},"arm":{},"validation":{}}"""
            }, 100_000)
        }
        // The session-only cut has no effect marker change, but its old epoch is fenced.
        assertFalse(VmHarness.onMain("stale pre-arm save") { store.save(stale) })
        core.setShotSelections("""{"bean":{"beanId":"$bagId","name":"Example bag"}}""")
        core.setCupDoseReading(18f, 1uL, 100_001uL)
        return vm
    }

    private fun finish(vm: MainViewModel, at: ULong, duration: ULong, disposition: ShotDisposition) {
        val core = VmHarness.bridge(vm)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), at)
        core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 0x03, 0x96.toByte()), at + 250uL)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), at + duration)
        assertEquals("shot", core.recipePendingKind())
        VmHarness.library(vm).captureCompletedShot(duration.toLong(), 0f, null, null,
            now = 100_000L + (at + duration).toLong(), shotId = "shot:caller-id", disposition = disposition)
        waitWork(VmHarness.library(vm))
    }

    @Test fun `actual UI gate blocks mutations until exact abort acknowledgement and keeps the real Undo`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val file = File(VmHarness.app().filesDir, LibraryStore.FILE_NAME)
        val journal = File(VmHarness.app().filesDir, RecipeCaptureJournal.FILE_NAME)
        val old = VmHarness.onMain("snapshot before physical capture") { LibraryStore(VmHarness.app(), coreJson).loadSnapshot() }
        var prepared: String? = null
        SafeFile.beforeRename = { if (it.name == "${journal.name}.tmp") {
            prepared = it.readText(); throw IOException("uncertain first journal rename")
        } }
        finish(vm, 1_000uL, 1_000uL, ShotDisposition.DiscardAborted)
        assertTrue(controller.recipeLibraryBlockedForTest)
        assertEquals(40f, remaining(vm))
        assertNull(VmHarness.ownState(vm).discardToastMessage)
        var ran = false
        assertFails { controller.mutateBean(bagId) { ran = true; it.copy(name = "Should not run") } }
        assertFalse(ran, "the ordinary edit lambda itself is fenced")
        assertFails { vm.setActiveBean(null) }
        assertEquals(bagId, VmHarness.ownState(vm).activeBeanId)
        SafeFile.beforeRename = { if (it.name == "${file.name}.tmp") throw IOException("uncertain bag rename") }
        controller.retryRecipeCompletionForTest(102_000)
        waitWork(controller)
        assertEquals(assertNotNull(prepared), journal.readText())
        assertTrue(controller.recipeLibraryBlockedForTest)
        assertEquals(40f, remaining(vm))
        SafeFile.beforeRename = {}
        controller.retryRecipeCompletionForTest(102_000)
        waitWork(controller)
        assertFalse(controller.recipeLibraryBlockedForTest)
        assertEquals(22f, remaining(vm))
        assertNotNull(VmHarness.ownState(vm).discardToastMessage)
        assertFalse(journal.exists())
        assertFalse(VmHarness.onMain("pre-capture library snapshot") { LibraryStore(VmHarness.app(), coreJson).save(old) })
        val marker = obj(file.readText()).getValue("recipeCaptureMarker")
        controller.mutateBean(bagId) { it.copy(name = "Renamed bag") }
        VmHarness.idleUntil("ordinary marked save") { file.readText().contains("Renamed bag") }
        assertEquals(marker, obj(file.readText()).getValue("recipeCaptureMarker"))
        assertEquals(22f, remaining(vm))

        // The actual Undo handler holds the returned capture and exact identity on failure.
        var keptRaw: String? = null
        SafeFile.beforeRename = { if (it.name == "${journal.name}.tmp") {
            keptRaw = it.readText(); throw IOException("uncertain Keep journal")
        } }
        vm.undoDiscardShot()
        waitWork(controller)
        assertTrue(controller.recipeLibraryBlockedForTest)
        assertNotNull(keptRaw)
        SafeFile.beforeRename = { if (it.name == "${journal.name}.tmp") assertEquals(keptRaw, it.readText()) }
        vm.undoDiscardShot()
        waitWork(controller)
        SafeFile.beforeRename = {}
        assertFalse(controller.recipeLibraryBlockedForTest)
        assertEquals(22f, remaining(vm))
        assertNull(VmHarness.ownState(vm).discardToastMessage)
        val row = VmHarness.rows(vm).single()
        assertTrue(row.id != "shot:caller-id")
        assertEquals(1, VmHarness.whole(vm, row.id).samples.size)
        val raw = obj(assertNotNull(controller.historyStoreForTest.truthRowJsonForTest(row.id)))
        vm.updateShot(row.id, 4, "Example annotation")
        waitWork(controller)
        val patched = obj(assertNotNull(controller.historyStoreForTest.truthRowJsonForTest(row.id)))
        assertEquals(raw - "metadata", patched - "metadata")
        assertEquals("Example annotation", VmHarness.rows(vm).single().notes)
        assertEquals(22f, remaining(vm))
    }

    @Test fun `a rebuilt owner recovers exact outstanding ground without inventing Undo`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val file = File(VmHarness.app().filesDir, LibraryStore.FILE_NAME)
        val journal = File(VmHarness.app().filesDir, RecipeCaptureJournal.FILE_NAME)
        SafeFile.beforeRename = { if (it.name == "${file.name}.tmp") throw IOException("synthetic bag rename failure") }
        finish(vm, 1_000uL, 1_000uL, ShotDisposition.DiscardAborted)
        assertTrue(controller.recipeLibraryBlockedForTest)
        assertTrue(journal.exists())
        assertEquals(40f, remaining(vm))
        SafeFile.beforeRename = {}
        VmHarness.end(viewModels)
        val rebuilt = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(rebuilt)
        val fresh = VmHarness.library(rebuilt)
        assertTrue(fresh.recipeLibraryBlockedForTest)
        assertEquals(40f, remaining(rebuilt))
        VmHarness.onMain("resume from exact durable checkpoint") { fresh.enableRecipeTestRoute(0, 103_000) }
        assertFalse(fresh.recipeLibraryBlockedForTest)
        assertFalse(journal.exists())
        assertEquals(22f, remaining(rebuilt))
        assertNull(VmHarness.ownState(rebuilt).discardToastMessage)
        rebuilt.undoDiscardShot()
        assertEquals(0, VmHarness.rows(rebuilt).size)
        assertEquals(22f, remaining(rebuilt))
    }

    @Test fun `expiry releases only the acknowledged physical Undo`() {
        val vm = setup()
        finish(vm, 1_000uL, 1_000uL, ShotDisposition.DiscardAborted)
        assertNotNull(VmHarness.ownState(vm).discardToastMessage)
        vm.consumeDiscardToast()
        assertNull(VmHarness.ownState(vm).discardToastMessage)
        vm.undoDiscardShot()
        assertEquals(0, VmHarness.rows(vm).size)
        assertEquals(22f, remaining(vm))
    }

    @Test fun `stale Undo persists only the actual ordinary raw row without another debit`() {
        val vm = setup(stepCount = 1)
        val controller = VmHarness.library(vm)
        finish(vm, 1_000uL, 1_000uL, ShotDisposition.DiscardAborted)
        assertEquals(22f, remaining(vm))
        finish(vm, 3_000uL, 12_000uL, ShotDisposition.Record)
        val after = remaining(vm)
        assertEquals(1, VmHarness.rows(vm).size)
        vm.undoDiscardShot()
        waitWork(controller)
        assertEquals(after, remaining(vm))
        val rows = VmHarness.rows(vm)
        assertEquals(2, rows.size)
        val ordinary = rows.single { it.run == null }
        assertEquals(1, VmHarness.whole(vm, ordinary.id).samples.size)
        assertFalse(obj(assertNotNull(controller.historyStoreForTest.truthRowJsonForTest(ordinary.id))).containsKey("run"))
        vm.undoDiscardShot()
        assertEquals(2, VmHarness.rows(vm).size)
        assertEquals(after, remaining(vm))
    }
}
