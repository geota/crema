package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.LibraryStore
import coffee.crema.beans.newBean
import coffee.crema.beans.savedGrind
import coffee.crema.core.NotificationSource
import coffee.crema.core.ShotDisposition
import coffee.crema.history.RecipeEntryCut
import coffee.crema.history.RecipeCaptureInbox
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assume.assumeFalse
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
        RecipeEntryCut.refuseForTest = { false }
        coffee.crema.history.HistoryStore.freeSpaceForTest = null
        VmHarness.end(viewModels)
    }

    private fun obj(raw: String) = Json.parseToJsonElement(raw).jsonObject
    /** Every commit the consumer writes, in order: a tap's change is written
     * afterwards, not returned by the tap (X66). */
    private fun commitsWritten(): MutableList<JsonObject> =
        mutableListOf<JsonObject>().also { list -> RecipeEntryCut.refuseForTest = { synchronized(list) { list += it }; false } }
    /** Delivery recording what it built in an inbox entry (X66): the step before anything is written. */
    private fun recording(f: File) = f.name.endsWith(".json.tmp") && "\"progress\"" in f.readText()
    private fun progressOf(f: File) = obj(f.readText()).getValue("progress").jsonObject
    /** The library's bag as saved, or null while a save is swapping the file. */
    private fun savedBag(file: File) = runCatching { obj(file.readText()).getValue("beans").jsonArray.single().jsonObject }.getOrNull()
    private fun waits(controller: LibraryController) = controller.recipeInboxKindsForTest.isNotEmpty()
    private fun remaining(vm: MainViewModel) = VmHarness.ownState(vm).beans.single().remaining
    private fun waitWork(controller: LibraryController) = VmHarness.idleUntil("recipe controller work") {
        controller.recipeDrainIdleForTest && controller.recipeWorkForTest?.isCompleted != false
    }

    private fun setup(stepCount: Int = 2, arm: Boolean = true, after: String = "", others: List<coffee.crema.core.Bean> = emptyList(), grinders: List<coffee.crema.core.Grinder> = emptyList()): MainViewModel {
        val bean = newBean("Example bag", null, null, null, 1).copy(id = bagId, remaining = 40f, bagSize = 40f)
        File(VmHarness.app().filesDir, LibraryStore.FILE_NAME).writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(beans = listOf(bean) + others, activeBeanId = bagId, grinders = grinders)))
        val vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        core.setWallClock(0uL, 100_000uL)
        waitWork(controller)
        if (!arm) {
            core.setShotSelections("""{"bean":{"beanId":"$bagId","name":"Example bag"}}""")
            core.setCupDoseReading(18f, 1uL, 100_001uL)
            return vm
        }
        val steps = (0 until stepCount).joinToString(",") { i ->
            """{"id":"s_shot000$i","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""
        } + after
        VmHarness.onMain("arm through actual controller") {
            controller.armRecipe {
                """{"at":{"monoMs":0,"wallMs":100000},"recipe":{"v":1,"id":"recipe:example","name":"Example drink","steps":[$steps],"createdAt":1,"updatedAt":1},"arm":{},"validation":{}}"""
            }
        }
        // The arm is written afterwards, by the consumer (X66).
        waitWork(controller)
        core.setShotSelections("""{"bean":{"beanId":"$bagId","name":"Example bag"}}""")
        core.setCupDoseReading(18f, 1uL, 100_001uL)
        return vm
    }

    private fun stepOf(row: coffee.crema.history.ShotRow): String =
        assertNotNull(row.run).jsonObject.getValue("stepId").jsonPrimitive.content

    /** The native completion identity a ShotCompleted output carries. */
    private fun captureOf(raw: String): UInt? = obj(raw).getValue("events").jsonArray
        .single { it.jsonObject.getValue("type").jsonPrimitive.content == "ShotCompleted" }
        .jsonObject.getValue("content").jsonObject["recipe_capture"]
        ?.takeUnless { it == JsonNull }?.jsonPrimitive?.content?.toUInt()

    /** One physical shot through real notifications; [frame] tells shots apart. */
    private fun pull(vm: MainViewModel, at: ULong, duration: ULong, frame: Byte = 3): String {
        val core = VmHarness.bridge(vm)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), at)
        core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, frame, 0x96.toByte()), at + 250uL)
        return core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), at + duration)
    }

    private fun finish(vm: MainViewModel, at: ULong, duration: ULong, disposition: ShotDisposition, wall: Long = 100_000L) {
        val core = VmHarness.bridge(vm)
        val done = pull(vm, at, duration)
        assertEquals("shot", core.recipePendingKind())
        VmHarness.library(vm).captureCompletedShot(duration.toLong(), 0f, null, null,
            now = wall + (at + duration).toLong(), shotId = "shot:caller-id", disposition = disposition, sampleCount = 1u,
            recipeCapture = assertNotNull(captureOf(done)))
        waitWork(VmHarness.library(vm))
    }

    /** A recipe cut writes nothing of the library's, so it never holds it: what a person changes
     * during one applies at once, and is there after it and at the next start. */
    @Test fun `the library changes as usual while a recipe entry is saved, or can't be`() {
        fun other(id: String) = newBean("Bag $id", null, null, null, 1).copy(id = id, remaining = 100f, bagSize = 250f)
        val grinder = coffee.crema.core.Grinder(id = "g", name = "Example grinder", scale = coffee.crema.core.GrindScale(0f, 50f, 1f, ""), updatedAt = 1L)
        val changes: List<Triple<String, (MainViewModel) -> Unit, (BeanLibrary) -> Boolean>> = listOf(
            Triple("a bag pick", { vm -> vm.setActiveBean("b") }, { it.activeBeanId == "b" }),
            Triple("a grinder pick", { vm -> vm.setActiveGrinder("g") }, { it.activeGrinderId == "g" }),
            Triple("a paired phone's bag pick", { vm ->
                val outcome = hubMachine(vm).run(coffee.crema.machine.MachineCommand.SetActiveBean("c"), coffee.crema.machine.CommandOrigin("remote", "Example phone"))
                assertFalse(outcome is coffee.crema.machine.CommandOutcome.Refused, "$outcome")
            }, { it.activeBeanId == "c" }),
            Triple("a bag saved", { vm -> vm.updateBean("b", "") { it.copy(name = "Renamed bag") } }, { l -> l.beans.single { it.id == "b" }.name == "Renamed bag" }),
            Triple("a bag archived", { vm -> vm.archiveBean("b") }, { l -> l.beans.single { it.id == "b" }.archivedAt != null }),
            Triple("a bag deleted", { vm -> vm.deleteBean("d") }, { l -> l.beans.none { it.id == "d" } }),
        )
        val failures = mutableListOf<String>()
        for (failing in listOf(false, true)) for ((change, make, made) in changes) {
            val what = "$change, ${if (failing) "an entry that can't be saved" else "in a cut"}"
            runCatching {
                VmHarness.end(viewModels)
                kotlinx.coroutines.runBlocking { coffee.crema.history.HistoryStore(VmHarness.app(), coreJson, 7).run { erase(); closeForTest() } }
                File(VmHarness.app().filesDir, RecipeCaptureInbox.DIR_NAME).deleteRecursively()
                SafeFile.openAllForTest()
                val vm = setup(others = listOf("b", "c", "d").map(::other), grinders = listOf(grinder))
                val controller = VmHarness.library(vm)
                fun shown() = VmHarness.ownState(vm).libraryFile()
                fun saved() = VmHarness.onMain("the file") { LibraryStore(VmHarness.app(), coreJson).load() }
                var ran = false
                fun act() {
                    ran = true
                    make(vm)
                    assertTrue(made(shown()), "$what: at once")
                }
                if (failing) SafeFile.beforeRename = { if (recording(it)) throw IOException("the entry can't be saved") }
                else controller.beforeRecipeCutReleaseForTest = { controller.beforeRecipeCutReleaseForTest = null; act() }
                finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
                if (failing) {
                    assertTrue(waits(controller), what)
                    VmHarness.onMain(change) { act() }
                    VmHarness.idleUntil("$what: saved while the entry waits") { made(saved()) }
                    SafeFile.beforeRename = {}
                    controller.retryRecipeCompletionForTest(102_000)
                    waitWork(controller)
                }
                assertTrue(ran, what)
                assertFalse(waits(controller), what)
                assertTrue(made(shown()), "$what: after the cut")
                assertEquals(22f, shown().beans.single { it.id == bagId }.remaining, "$what: the shot took")
                VmHarness.idleUntil("$what: saved") { saved().let { l -> made(l) && l.beans.single { it.id == bagId }.remaining == 22f } }
                VmHarness.end(viewModels)
                val next = VmHarness.build(viewModels)
                VmHarness.awaitStartupLoaded(next)
                assertTrue(made(VmHarness.ownState(next).libraryFile()), "$what: at the next start")
                assertEquals(22f, VmHarness.ownState(next).beans.single { it.id == bagId }.remaining, what)
            }.onFailure { failures += "$what: ${it.message}"; SafeFile.beforeRename = {} }
        }
        assertEquals(emptyList(), failures)
    }

    /** #645: a shot's capture is asked for under the completion's id, and kept under its row's, once the row is written. */
    @Test fun `a recipe's shot that waits to be saved keeps its capture under its row's id`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val captures = coffee.crema.capture.ShotCaptureStore(VmHarness.app())
        SafeFile.beforeRename = { if (recording(it)) throw IOException("the entry can't be saved") }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        VmHarness.onMain("the capture") { controller.saveShotCapture("shot:caller-id", "{}\n", toMs = 13_000L) }
        VmHarness.idle()
        assertEquals(emptySet(), captures.ids(), "no row yet")
        SafeFile.beforeRename = {}
        controller.retryRecipeCompletionForTest(102_000)
        waitWork(controller)
        val row = VmHarness.rows(vm).single().id
        VmHarness.idleUntil("the capture") { captures.ids().isNotEmpty() }
        assertEquals(setOf(row), captures.ids())
        assertTrue("Example bag" in captures.read(row)!!, "with the shot's context line")
    }

    /** The one change a waiting entry can feel: its bag is gone when it is written. */
    @Test fun `a shot whose bag was deleted while it waited is saved, and takes from none`() {
        val vm = setup(others = listOf(newBean("Bag b", null, null, null, 1).copy(id = "b", remaining = 100f, bagSize = 250f)))
        val controller = VmHarness.library(vm)
        SafeFile.beforeRename = { if (recording(it)) throw IOException("the entry can't be saved") }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertTrue(waits(controller))
        VmHarness.onMain("the bag deleted") { vm.deleteBean(bagId) }
        SafeFile.beforeRename = {}
        controller.retryRecipeCompletionForTest(102_000)
        waitWork(controller)
        assertFalse(waits(controller))
        assertEquals(1, VmHarness.rows(vm).size)
        assertEquals(listOf("b" to 100f), VmHarness.ownState(vm).beans.map { it.id to it.remaining })
    }

    /** The same over a start on which the history won't open (#860): the bag is deleted while it is
     * closed, and the shot is written once it opens again. */
    @Test fun `a shot whose bag was deleted while the history was closed is saved, and takes from none`() {
        val vm = setup(others = listOf(newBean("Bag b", null, null, null, 1).copy(id = "b", remaining = 100f, bagSize = 250f)))
        SafeFile.beforeRename = { if (recording(it)) throw IOException("the entry can't be saved") }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertTrue(waits(VmHarness.library(vm)))
        VmHarness.end(viewModels)
        SafeFile.beforeRename = {}
        val marker = File(VmHarness.app().filesDir, coffee.crema.history.HistoryStore.SQLITE_MARKER_NAME)
        val saved = marker.readBytes()
        assertTrue(marker.delete() && marker.mkdirs(), "a directory: its read fails with an I/O error")
        fun next() = VmHarness.build(viewModels).also { VmHarness.awaitStartupLoaded(it); VmHarness.idle() }
        val closed = next()
        assertEquals(coffee.crema.history.HistoryHealth.UNAVAILABLE, VmHarness.library(closed).historyHealthForTest)
        VmHarness.onMain("the bag deleted") { closed.deleteBean(bagId) }
        VmHarness.idleUntil("the delete saved") { VmHarness.onMain("the file") { LibraryStore(VmHarness.app(), coreJson).load() }.beans.none { it.id == bagId } }
        VmHarness.end(viewModels)
        assertTrue(marker.delete())
        marker.writeBytes(saved)
        val open = next()
        VmHarness.idleUntil("the shot written") { !waits(VmHarness.library(open)) }
        assertEquals(1, VmHarness.rows(open).size)
        assertEquals(listOf("b" to 100f), VmHarness.ownState(open).beans.map { it.id to it.remaining })
    }

    /** And in the running app (#860): the history opens, but the shot can't be written, so recipes
     * stay off and the next try, by itself, writes it. Its bag is there, or was [deleted] meanwhile. */
    private fun comesBackWithAShotWaiting(deleted: Boolean) {
        val vm = setup(others = listOf(newBean("Bag b", null, null, null, 1).copy(id = "b", remaining = 100f, bagSize = 250f)))
        SafeFile.beforeRename = { if (recording(it)) throw IOException("the entry can't be saved") }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertTrue(waits(VmHarness.library(vm)))
        VmHarness.end(viewModels)
        val marker = File(VmHarness.app().filesDir, coffee.crema.history.HistoryStore.SQLITE_MARKER_NAME)
        val saved = marker.readBytes()
        assertTrue(marker.delete() && marker.mkdirs(), "a directory: its read fails with an I/O error")
        val closed = VmHarness.build(viewModels).also { VmHarness.awaitStartupLoaded(it) }
        val controller = VmHarness.library(closed)
        if (deleted) VmHarness.onMain("the bag deleted") { closed.deleteBean(bagId) }
        fun off() = VmHarness.ownState(closed).recipeRun.off
        assertEquals(RecipesOff.HistoryClosed, off())

        assertTrue(marker.delete())
        marker.writeBytes(saved)
        closed.retryHistory()
        VmHarness.idleUntil("the try") { !closed.historyWorkForTest }
        assertEquals(coffee.crema.history.HistoryHealth.OK, controller.historyHealthForTest)
        assertEquals(RecipesOff.ShotWaits, off())
        assertTrue(waits(controller))
        assertFalse(controller.recipeRouteReadyNow)

        SafeFile.beforeRename = {}
        VmHarness.advance(15_000)
        VmHarness.idleUntil("recipes back") { controller.recipeRouteReadyNow }
        assertNull(off())
        // The route's own entry, for its opening, may still be on its way.
        assertFalse("shot" in controller.recipeInboxKindsForTest)
        VmHarness.settleBags(closed)
        assertEquals(1, VmHarness.rows(closed).size)
        assertEquals(if (deleted) listOf("b" to 100f) else listOf(bagId to 22f, "b" to 100f), VmHarness.ownState(closed).beans.map { it.id to it.remaining })
    }

    @Test fun `a history that opens late takes the waiting recipe shot, then recipes come back`() = comesBackWithAShotWaiting(deleted = false)

    @Test fun `so does one whose bag was deleted meanwhile`() = comesBackWithAShotWaiting(deleted = true)

    /** The history is lost while a recipe's shot waits to be written (#860): whatever the person
     * chooses, the shot is kept as an ordinary one, its bag pays once, and recipes come back. */
    private fun lostWithAShotWaiting(choice: LibraryController.LostChoice, past: List<String>) {
        val vm = setup()
        // An earlier shot, and with it today's daily copy.
        kotlinx.coroutines.runBlocking {
            VmHarness.library(vm).historyStoreForTest.save(listOf(coffee.crema.history.StoredShot(id = "past", completedAtMs = 50_000, durationMs = 28_000)))
        }
        SafeFile.beforeRename = { if (recording(it)) throw IOException("the entry can't be saved") }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertTrue(waits(VmHarness.library(vm)))
        VmHarness.end(viewModels)
        SafeFile.beforeRename = {}
        val database = File(File(VmHarness.app().filesDir, coffee.crema.history.HistoryStore.SQLITE_DIR), "history.db")
        for (end in listOf("", "-wal", "-shm")) File(database.path + end).delete()
        val lost = VmHarness.build(viewModels).also { VmHarness.awaitStartupLoaded(it) }
        val controller = VmHarness.library(lost)
        assertEquals(coffee.crema.history.HistoryHealth.LOST, controller.historyHealthForTest)
        assertEquals(listOf("shot"), controller.recipeInboxKindsForTest.take(1), "it still waits")

        lost.resolveLostHistory(choice)
        VmHarness.idleUntil("$choice: recipes back") { controller.recipeRouteReadyNow }
        assertNull(VmHarness.ownState(lost).recipeRun.off)
        assertFalse("shot" in controller.recipeInboxKindsForTest)
        VmHarness.settleBags(lost)
        val row = VmHarness.rows(lost).single { it.id != "past" }
        assertEquals(past, VmHarness.rows(lost).map { it.id } - row.id)
        assertNull(row.run, "an ordinary shot")
        assertEquals(18f, row.bagDebitG)
        assertEquals(22f, remaining(lost), "off the bag once")
        waitWork(controller)
        // And at the next start.
        VmHarness.end(viewModels)
        val next = VmHarness.build(viewModels).also { VmHarness.awaitStartupLoaded(it) }
        VmHarness.settleBags(next)
        assertEquals((past + row.id).toSet(), VmHarness.rows(next).map { it.id }.toSet())
        assertEquals(22f, remaining(next))
    }

    @Test fun `a lost history started empty keeps the waiting recipe shot as an ordinary one`() =
        lostWithAShotWaiting(LibraryController.LostChoice.START_EMPTY, emptyList())

    @Test fun `so does one restored from the daily copy`() =
        lostWithAShotWaiting(LibraryController.LostChoice.SNAPSHOT, listOf("past"))

    @Test fun `so does one recovered from the old copy`() =
        lostWithAShotWaiting(LibraryController.LostChoice.OLD_COPY, emptyList())

    /** A shot written late never puts its grind back over one saved after it finished; one saved
     * before it, or by the shot ahead of it, it replaces as ever. */
    @Test fun `a shot that waited leaves a grind saved after it alone`() {
        val vm = setup(grinders = listOf(coffee.crema.core.Grinder(id = "g", name = "Example grinder", scale = coffee.crema.core.GrindScale(0f, 50f, 0.5f, ""), updatedAt = 1L)))
        val controller = VmHarness.library(vm)
        VmHarness.onMain("auto-save") { vm.setGrindAutoSave(true) }
        fun grind() = VmHarness.ownState(vm).beans.single().savedGrind("g")?.grind
        fun save(grind: String) = VmHarness.onMain("the grind saved") {
            val opened = VmHarness.ownState(vm).beans.single()
            vm.updateBean(bagId, "", null, opened) { it.copy(grinds = listOf(coffee.crema.core.BagGrind("g", "Example grinder", grind, starred = false))) }
        }
        fun shot(at: ULong, grind: String, wall: Long = 100_000L) {
            VmHarness.bridge(vm).setShotSelections(
                """{"bean":{"beanId":"$bagId","name":"Example bag"},"grinderId":"g","grinderName":"Example grinder","grind":"$grind"}""")
            finish(vm, at, 12_000uL, ShotDisposition.Record, wall)
        }
        fun waiting(work: () -> Unit) {
            SafeFile.beforeRename = { if (recording(it)) throw IOException("the entry can't be saved") }
            work()
            assertTrue(waits(controller))
            SafeFile.beforeRename = {}
            controller.retryRecipeCompletionForTest(102_000)
            waitWork(controller)
            assertFalse(waits(controller))
        }
        waiting { shot(1_000uL, "11"); shot(21_000uL, "12") }
        assertEquals("12", grind(), "the later of two that waited")
        waiting { shot(41_000uL, "12.5"); save("14") }
        assertEquals("14", grind(), "saved after the shot")
        waiting { shot(61_000uL, "13", wall = System.currentTimeMillis()) }
        assertEquals("13", grind(), "saved before the shot")
    }

    /** Erase all, with an entry waiting that can't be saved: it goes too. */
    @Test fun `erase takes a waiting recipe entry along`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        SafeFile.beforeRename = { if (recording(it)) throw IOException("the entry can't be saved") }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertTrue(waits(controller))
        val erase = VmHarness.onMain("erase") { vm.eraseAll() }
        VmHarness.idleUntil("the erase") { erase.isCompleted }
        SafeFile.beforeRename = {}
        assertFalse(pending())
        assertTrue(VmHarness.ownState(vm).beans.isEmpty() && VmHarness.rows(vm).isEmpty())
    }

    /** What a paired phone's commands run on. */
    private fun hubMachine(vm: MainViewModel): coffee.crema.machine.LocalMachine =
        MainViewModel::class.java.getDeclaredMethod("getMachine").apply { isAccessible = true }.invoke(vm) as coffee.crema.machine.LocalMachine

    @Test fun `an abort that can't be written holds no library edit, and keeps the real Undo`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val file = File(VmHarness.app().filesDir, LibraryStore.FILE_NAME)
        SafeFile.beforeRename = { if (recording(it)) throw IOException("uncertain first journal rename") }
        finish(vm, 1_000uL, 1_000uL, ShotDisposition.DiscardAborted)
        assertTrue(controller.recipeWaits)
        assertEquals(40f, remaining(vm))
        assertNull(VmHarness.ownState(vm).discardToastMessage)
        SafeFile.beforeRename = { if (it.name == "${file.name}.tmp") throw IOException("uncertain bag rename") }
        controller.retryRecipeCompletionForTest(102_000)
        waitWork(controller)
        // The bag is history.db's (X70): a library that can't be saved holds nothing back.
        assertEquals(40f, VmHarness.onMain("the library on disk") { LibraryStore(VmHarness.app(), coreJson).loadSnapshot().library.beans.single().remaining })
        SafeFile.beforeRename = {}
        assertFalse(controller.recipeWaits)
        assertEquals(22f, remaining(vm))
        assertNotNull(VmHarness.ownState(vm).discardToastMessage)
        assertFalse(pending())
        controller.mutateBean(bagId) { it.copy(name = "Renamed bag") }
        VmHarness.idleUntil("the next save, with the copy of its weight") {
            savedBag(file)?.let { it.getValue("name").jsonPrimitive.content == "Renamed bag" && it.getValue("remaining").jsonPrimitive.content == "22.0" } == true
        }
        assertEquals(22f, remaining(vm))

        // The actual Undo handler holds the returned capture and exact identity on failure.
        var keptRaw: String? = null
        SafeFile.beforeRename = { if (recording(it)) {
            keptRaw = it.readText(); throw IOException("uncertain Keep journal")
        } }
        vm.undoDiscardShot()
        waitWork(controller)
        assertTrue(controller.recipeWaits)
        assertNotNull(keptRaw)
        // The kept shot's commit, numbered, is held until the inbox takes it:
        // the same commit, stored before anything else.
        assertFalse(waits(controller))
        val keptCommit = obj(assertNotNull(keptRaw)).getValue("progress").jsonObject.getValue("commit")
        SafeFile.beforeRename = { if (recording(it)) assertEquals(keptCommit, progressOf(it).getValue("commit")) }
        controller.retryRecipeCompletionForTest(102_000)
        waitWork(controller)
        SafeFile.beforeRename = {}
        assertFalse(controller.recipeWaits)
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

    @Test fun `a library killed before it has the ground's weight gets it at the next start, with no Undo invented`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val file = File(VmHarness.app().filesDir, LibraryStore.FILE_NAME)
        fun onDisk() = savedBag(file)?.getValue("remaining")?.jsonPrimitive?.content
        SafeFile.beforeRename = { if (it.name == "${file.name}.tmp") throw IOException("synthetic bag rename failure") }
        finish(vm, 1_000uL, 1_000uL, ShotDisposition.DiscardAborted)
        assertFalse(controller.recipeWaits)
        assertFalse(pending())
        assertEquals(22f, remaining(vm))
        VmHarness.end(viewModels)
        assertEquals("40.0", onDisk())
        SafeFile.beforeRename = {}
        val rebuilt = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(rebuilt)
        VmHarness.idleUntil("the bags compared, and saved") { remaining(rebuilt) == 22f && onDisk() == "22.0" }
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

    @Test fun `neither a recipe entry nor a save from before brings an erased library back`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val store = LibraryStore(VmHarness.app(), coreJson)
        val file = File(VmHarness.app().filesDir, LibraryStore.FILE_NAME)
        val old = VmHarness.onMain("a snapshot from before") { store.loadSnapshot() }
        assertTrue(VmHarness.onMain("the erase") { store.erase() }.isEmpty())
        assertFalse(VmHarness.onMain("its late save") { store.save(old) { old.library.beans } })
        VmHarness.onMain("checkpoint") { controller.recipeCheckpoint(1, 100_001) }
        waitWork(controller)
        assertFalse(controller.recipeWaits, "written")
        assertFalse(file.exists())
    }

    @Test fun `runner Redo retains exact positive owner until rowless loss and closes linked group without summary`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val runId = obj(core.recipeRunViewJson()).getValue("runId").jsonPrimitive.content
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        val history = controller.historyStoreForTest
        val shot = VmHarness.rows(vm).single()
        val raw = assertNotNull(history.truthRowJsonForTest(shot.id))
        val afterGround = remaining(vm)
        val written = commitsWritten()
        var frozen: String? = null
        SafeFile.beforeRename = { if (recording(it)) {
            frozen = it.readText(); throw IOException("synthetic runner rename failure")
        } }
        // The tap moves the run; its change is written afterwards (X66).
        VmHarness.onMain("runner Redo") { controller.recipeRunnerAction(runId, "s_shot0000", "redo", 13_100, 113_100) }
        waitWork(controller)
        assertTrue(controller.recipeWaits)
        assertNotNull(frozen)
        assertTrue(written.isEmpty(), "nothing is written before its commit is recorded")
        SafeFile.beforeRename = { if (recording(it)) assertEquals(frozen, it.readText()) }
        controller.retryRecipeCompletionForTest(113_150)
        waitWork(controller)
        SafeFile.beforeRename = {}
        assertFalse(controller.recipeWaits)
        val redo = written.single()
        assertTrue(redo.getValue("rows").jsonArray.isEmpty())
        val owner = redo.getValue("checkpoint").jsonObject.getValue("openRun").jsonObject.getValue("shots").jsonArray.single()
        assertEquals(shot.id, owner.jsonObject.getValue("id").jsonPrimitive.content)
        assertEquals(raw, history.truthRowJsonForTest(shot.id))
        assertEquals(afterGround, remaining(vm))
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 14_000uL)
        val reset = core.reset()
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 15_000uL)
        assertEquals("session", core.recipePendingKind())
        SafeFile.beforeRename = { if (recording(it)) {
            frozen = it.readText(); throw IOException("synthetic rowless rename failure")
        } }
        VmHarness.deliverCoreOutput(vm, reset)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        assertTrue(controller.recipeWaits)
        assertNull(core.recipePendingKind(), "the actual destructive native head is retained by the shell")
        SafeFile.beforeRename = { if (recording(it)) assertEquals(frozen, it.readText()) }
        controller.retryRecipeCompletionForTest(115_001)
        waitWork(controller)
        SafeFile.beforeRename = {}
        assertFalse(controller.recipeWaits)
        val release = obj(assertNotNull(frozen)).getValue("progress").jsonObject.getValue("commit").jsonObject
        assertEquals(owner, release.getValue("released_shots").jsonArray.single().jsonObject.getValue("owner"))
        assertTrue(release.getValue("rows").jsonArray.isEmpty())
        assertEquals(raw, history.truthRowJsonForTest(shot.id))
        assertEquals(afterGround, remaining(vm))
        val source = assertNotNull(history.backupSource { error("canonical recipe row must bypass flat serialization") })
        // X42 amended (#1013): the shot linked to the open run is backed up; the open run is not.
        source.openWalk().use { walk ->
            assertEquals(1, walk.count)
            assertEquals(raw, walk.next(5).single().nativeRaw)
            assertTrue(walk.exportRuns().isEmpty())
        }
        VmHarness.onMain("MarkDone lost first flow") { controller.recipeRunnerAction(runId, "s_shot0000", "markDone", 15_100, 115_100) }
        waitWork(controller)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 16_000uL)
        core.reset()
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 17_000uL)
        assertNull(core.recipePendingKind())
        VmHarness.onMain("checkpoint real final lost flow") { controller.recipeCheckpoint(17_000, 117_000) }
        VmHarness.onMain("terminal MarkDone uses native linked-group evidence") {
            controller.recipeRunnerAction(runId, "s_shot0001", "markDone", 17_100, 117_100)
        }
        waitWork(controller)
        // Its summary row is only a fallback for a run with no rows: this run has one.
        assertTrue("run_only_if_no_rows" in written.last())
        assertEquals(afterGround, remaining(vm))
        assertEquals(raw, history.truthRowJsonForTest(shot.id))
        source.openWalk().use { walk ->
            assertEquals(1, walk.count)
            assertEquals(raw, walk.next(5).single().nativeRaw)
            val record = obj(walk.exportRuns().single())
            assertEquals(runId, record.getValue("id").jsonPrimitive.content)
            assertTrue(record["summaryShotId"].let { it == null || it == JsonNull }, "no summary")
        }
    }

    /** X67: an edit still waiting for room on the disk isn't undone in memory by a capture that lands the same shot's row. */
    @Test fun `an upload's id that couldn't be saved outlives the Redo that releases its shot`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val history = controller.historyStoreForTest
        val runId = obj(core.recipeRunViewJson()).getValue("runId").jsonPrimitive.content
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        val shot = VmHarness.rows(vm).single()
        coffee.crema.history.HistoryStore.faults += coffee.crema.history.MigrationFault.DISK_FULL
        try {
            assertNotNull(history.update(shot.id) { it.copy(visualizerId = "vis-example") })
            assertFalse(kotlinx.coroutines.runBlocking { history.flush() }, "the disk is full: journaled")
        } finally {
            coffee.crema.history.HistoryStore.faults -= coffee.crema.history.MigrationFault.DISK_FULL
        }
        VmHarness.onMain("redo") { controller.recipeRunnerAction(runId, "s_shot0000", "redo", 13_100, 113_100) }
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 14_000uL)
        val reset = core.reset()
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 15_000uL)
        VmHarness.deliverCoreOutput(vm, reset)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        assertFalse(controller.recipeWaits, "the release landed")
        assertEquals("vis-example", assertNotNull(history.row(shot.id)).visualizerId, "in memory")
        assertTrue(kotlinx.coroutines.runBlocking { history.flush() })
        assertEquals("vis-example", obj(assertNotNull(history.truthRowJsonForTest(shot.id))).getValue("visualizerId").jsonPrimitive.content)
    }

    @Test fun `actual shot event behind rowless head retains its own frozen context through delayed and failed drains`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val history = controller.historyStoreForTest
        val runId = obj(core.recipeRunViewJson()).getValue("runId").jsonPrimitive.content
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        val first = VmHarness.rows(vm).single()
        val firstRaw = assertNotNull(history.truthRowJsonForTest(first.id))
        val afterFirst = assertNotNull(remaining(vm))
        assertEquals(22f, afterFirst)
        VmHarness.onMain("redo prior actual owner") { controller.recipeRunnerAction(runId, "s_shot0000", "redo", 13_100, 113_100) }
        waitWork(controller)
        // Delay delivering reset's rowless output until the following actual
        // physical completion is sealed in native FIFO behind the release.
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 14_000uL)
        core.reset()
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 15_000uL)
        assertEquals("session", core.recipePendingKind())
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 16_000uL)
        core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 0x05, 0x96.toByte()), 16_250uL)
        val physical = core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 28_000uL)
        assertEquals("session", core.recipePendingKind(), "the physical completion is queued BEHIND the rowless release")
        vm.setBaristaName("Completion example")
        var releaseRaw: String? = null
        SafeFile.beforeRename = { if (recording(it)) {
            releaseRaw = it.readText(); throw IOException("synthetic rowless first rename failure")
        } }
        // The real ShotCompleted handler must freeze the physical context
        // before persistence, even though recipePendingKind is session.
        VmHarness.deliverCoreOutput(vm, physical)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        assertTrue(controller.recipeWaits)
        assertNull(core.recipePendingKind(), "both heads are stored in the inbox")
        assertEquals(listOf("session", "shot"), controller.recipeInboxKindsForTest)
        val eventShot = assertNotNull(VmHarness.ownState(vm).lastShot)
        val rowless = obj(assertNotNull(releaseRaw)).getValue("progress").jsonObject.getValue("commit").jsonObject
        assertTrue(rowless.getValue("rows").jsonArray.isEmpty())
        assertEquals(first.id, rowless.getValue("released_shots").jsonArray.single().jsonObject.getValue("owner").jsonObject.getValue("id").jsonPrimitive.content)
        assertEquals(afterFirst, remaining(vm), "a failed rowless drain debits nothing")
        // A later UI context may not replace the one belonging to the event.
        vm.setBaristaName("Later example")
        val written = mutableListOf<String>()
        var shotRaw: String? = null
        SafeFile.beforeRename = { if (recording(it)) {
            val raw = it.readText()
            written += raw
            if (obj(raw).getValue("progress").jsonObject.getValue("commit").jsonObject.getValue("rows").jsonArray.isNotEmpty()) {
                shotRaw = raw; throw IOException("synthetic physical journal rename failure")
            }
        } }
        // Second, delayed drain: the release commits, then the physical head
        // fails after consuming exactly its own queued context.
        controller.retryRecipeCompletionForTest(128_001)
        waitWork(controller)
        assertTrue(controller.recipeWaits)
        assertEquals(2, written.size)
        assertEquals(releaseRaw, written.first())
        assertEquals(assertNotNull(shotRaw), written.last())
        assertNull(core.recipePendingKind(), "the native physical head was taken once, never re-taken")
        assertEquals(afterFirst, remaining(vm), "a failed physical drain debits nothing")
        vm.setBaristaName("Even later example")
        written.clear()
        SafeFile.beforeRename = { if (recording(it)) written += it.readText() }
        controller.retryRecipeCompletionForTest(128_002)
        waitWork(controller)
        SafeFile.beforeRename = {}
        assertFalse(controller.recipeWaits)
        assertEquals(listOf(shotRaw), written, "the retry delivers the identical frozen physical capture")
        val capture = obj(written.single()).getValue("progress").jsonObject.getValue("commit").jsonObject
        val savedRaw = capture.getValue("rows").jsonArray.single().jsonObject.getValue("row_json").jsonPrimitive.content
        val savedId = obj(savedRaw).getValue("id").jsonPrimitive.content
        assertTrue(savedId != eventShot.id && savedId != first.id)
        assertEquals(savedRaw, history.truthRowJsonForTest(savedId))
        assertEquals(firstRaw, history.truthRowJsonForTest(first.id))
        val saved = VmHarness.whole(vm, savedId)
        assertEquals(eventShot.completedAtMs, saved.completedAtMs)
        assertEquals("Completion example", saved.barista)
        assertEquals(1, saved.samples.size)
        assertEquals(5, saved.samples.single().frameNumber)
        assertEquals(savedId, VmHarness.ownState(vm).lastShot?.id)
        // Exactly one debit, the physical capture's own, across all attempts.
        val dose = capture.getValue("component_debit").jsonObject.getValue("doseG").jsonPrimitive.content.toFloat()
        assertEquals(afterFirst - dose, remaining(vm))
        assertEquals(2, VmHarness.rows(vm).size)
        // Nothing is left queued: a further drain writes and debits nothing.
        written.clear()
        SafeFile.beforeRename = { if (recording(it)) written += it.readText() }
        controller.retryRecipeCompletionForTest(128_003)
        waitWork(controller)
        SafeFile.beforeRename = {}
        assertTrue(written.isEmpty())
        assertEquals(afterFirst - dose, remaining(vm))
        assertEquals(0, controller.recipeContextCountForTest, "every queued context was consumed by its own head")
    }

    @Test fun `reconnect mid-flow without Idle records the claimless shot unowned and a claimed shot keeps its own context`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val runId = obj(core.recipeRunViewJson()).getValue("runId").jsonPrimitive.content
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        val first = VmHarness.rows(vm).single()
        val firstRaw = assertNotNull(controller.historyStoreForTest.truthRowJsonForTest(first.id))
        assertEquals(22f, remaining(vm))
        VmHarness.onMain("redo prior actual owner") { controller.recipeRunnerAction(runId, "s_shot0000", "redo", 13_100, 113_100) }
        waitWork(controller)
        // The link drops while the redo pours; reset's rowless release is
        // still undelivered when the machine is seen again, mid-pour.
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 14_000uL)
        core.reset()
        assertEquals("session", core.recipePendingKind())
        val unseen = pull(vm, 15_000uL, 12_000uL, frame = 4)
        val unowned = assertNotNull(captureOf(unseen), "a claimless completion behind a release still names its own head")
        assertEquals("session", core.recipePendingKind())
        vm.setBaristaName("Unseen example")
        VmHarness.deliverCoreOutput(vm, unseen)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        VmHarness.idleUntil("the unowned ordinary row") { VmHarness.rows(vm).size == 2 }
        assertNull(core.recipePendingKind())
        assertEquals(0, controller.recipeContextCountForTest)
        val plain = VmHarness.rows(vm).single { it.id != first.id }
        val plainShot = VmHarness.whole(vm, plain.id)
        assertNull(plain.run, "the claimless shot belongs to no run")
        assertEquals("Unseen example", plainShot.barista)
        assertEquals(4, plainShot.samples.single().frameNumber)
        val afterPlain = assertNotNull(remaining(vm))
        assertEquals(22f - (plainShot.bagDebitG ?: 0f), afterPlain, "one ordinary debit, its own")
        // The genuinely claimed redo after a seen Idle.
        vm.setBaristaName("Claimed example")
        val claimedOut = pull(vm, 30_000uL, 12_000uL, frame = 5)
        val claimed = assertNotNull(captureOf(claimedOut))
        assertTrue(claimed != unowned)
        VmHarness.deliverCoreOutput(vm, claimedOut)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        assertNull(core.recipePendingKind())
        assertEquals(0, controller.recipeContextCountForTest)
        val rows = VmHarness.rows(vm)
        assertEquals(3, rows.size)
        val redo = rows.single { it.id != first.id && it.id != plain.id }
        val redoShot = VmHarness.whole(vm, redo.id)
        assertEquals("Claimed example", redoShot.barista)
        assertEquals(5, redoShot.samples.single().frameNumber)
        assertEquals("s_shot0000", stepOf(redo))
        assertEquals(firstRaw, controller.historyStoreForTest.truthRowJsonForTest(first.id))
    }

    @Test fun `two completions delivered in swapped order each take their own context`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val firstOut = pull(vm, 1_000uL, 12_000uL, frame = 3)
        val secondOut = pull(vm, 14_000uL, 12_000uL, frame = 6)
        val firstId = assertNotNull(captureOf(firstOut))
        val secondId = assertNotNull(captureOf(secondOut))
        assertTrue(firstId != secondId)
        assertEquals(firstId, core.recipePendingCapture())
        // A later sender's output lands first: its context waits for its own head.
        vm.setBaristaName("Second example")
        VmHarness.deliverCoreOutput(vm, secondOut)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        assertEquals(firstId, core.recipePendingCapture(), "the earlier head is not given the later context")
        assertEquals(1, controller.recipeContextCountForTest)
        assertTrue(VmHarness.rows(vm).isEmpty())
        assertTrue(controller.recipeWaits, "a head still waits in the core (#1047 R2)")
        vm.setBaristaName("First example")
        VmHarness.deliverCoreOutput(vm, firstOut)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        assertNull(core.recipePendingKind())
        assertFalse(controller.recipeWaits)
        assertEquals(0, controller.recipeContextCountForTest)
        val byStep = VmHarness.rows(vm).associateBy { stepOf(it) }
        assertEquals(setOf("s_shot0000", "s_shot0001"), byStep.keys)
        val one = VmHarness.whole(vm, byStep.getValue("s_shot0000").id)
        val two = VmHarness.whole(vm, byStep.getValue("s_shot0001").id)
        assertEquals("First example", one.barista)
        assertEquals(3, one.samples.single().frameNumber)
        assertEquals("Second example", two.barista)
        assertEquals(6, two.samples.single().frameNumber)
    }

    @Test fun `a completion landing while a drain cut still holds the writer is drained without a retry`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val firstOut = pull(vm, 1_000uL, 12_000uL, frame = 3)
        var lateOut: String? = null
        controller.beforeRecipeCutReleaseForTest = {
            controller.beforeRecipeCutReleaseForTest = null
            // The drain has already seen an empty native FIFO; its cut has
            // not released the writer token yet.
            assertNull(core.recipePendingKind())
            assertTrue(controller.recipeWaits)
            val late = pull(vm, 14_000uL, 12_000uL, frame = 6).also { lateOut = it }
            VmHarness.deliverCoreOutput(vm, late)
            VmHarness.drainCoreLane(vm)
            assertEquals(1, controller.recipeContextCountForTest)
        }
        VmHarness.deliverCoreOutput(vm, firstOut)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        assertNotNull(lateOut)
        assertNull(core.recipePendingKind(), "the late completion drained in the same worker, no explicit retry")
        assertEquals(0, controller.recipeContextCountForTest)
        assertFalse(controller.recipeWaits)
        assertEquals(setOf("s_shot0000", "s_shot0001"), VmHarness.rows(vm).map { stepOf(it) }.toSet())
    }

    @Test fun `a physical journal rename failure after the destructive take survives a process restart`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        var prepared: String? = null
        SafeFile.beforeRename = { if (recording(it)) {
            prepared = it.readText(); throw IOException("synthetic physical journal rename failure")
        } }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertTrue(controller.recipeWaits)
        assertNull(core.recipePendingKind(), "the native head is in the inbox")
        assertTrue(pending())
        assertEquals(40f, remaining(vm))
        // Kill: the in-memory handle and native core are gone.
        SafeFile.beforeRename = {}
        VmHarness.end(viewModels)
        val rebuilt = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(rebuilt)
        val fresh = VmHarness.library(rebuilt)
        waitWork(fresh)
        // Boot recovery delivers the staged capture, whatever the route (#1040 review 2).
        assertFalse(fresh.recipeWaits)
        assertFalse(pending())
        val capture = obj(assertNotNull(prepared)).getValue("progress").jsonObject.getValue("commit").jsonObject
        val savedRaw = capture.getValue("rows").jsonArray.single().jsonObject.getValue("row_json").jsonPrimitive.content
        val savedId = obj(savedRaw).getValue("id").jsonPrimitive.content
        assertEquals(savedRaw, fresh.historyStoreForTest.truthRowJsonForTest(savedId))
        assertEquals(savedId, VmHarness.rows(rebuilt).single().id)
        val dose = capture.getValue("component_debit").jsonObject.getValue("doseG").jsonPrimitive.content.toFloat()
        assertEquals(40f - dose, remaining(rebuilt), "exactly the captured debit")
    }

    @Test fun `terminal MarkDone of real empty lost flow yields only a native light summary without ground`() {
        val vm = setup(stepCount = 1)
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val runId = obj(core.recipeRunViewJson()).getValue("runId").jsonPrimitive.content
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL)
        core.reset()
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 2_000uL)
        assertNull(core.recipePendingKind())
        val written = commitsWritten()
        VmHarness.onMain("checkpoint lost initial machine flow") { controller.recipeCheckpoint(2_000, 102_000) }
        VmHarness.onMain("terminal MarkDone receives exact empty-group evidence") {
            controller.recipeRunnerAction(runId, "s_shot0000", "markDone", 2_100, 102_100)
        }
        waitWork(controller)
        val terminal = written.last()
        val row = VmHarness.rows(vm).single()
        assertTrue(row.runOnly)
        assertEquals(0, VmHarness.whole(vm, row.id).samples.size)
        assertNull(row.bagDebitG)
        assertEquals(40f, remaining(vm))
        assertEquals(row.id, obj(terminal.getValue("closed_run_json").jsonPrimitive.content).getValue("summaryShotId").jsonPrimitive.content)
    }


    /** Redo the first shot, then a reconnect mid-pour: the claimless
     * completion is queued natively behind reset's rowless release. */
    private fun unownedBehindRelease(vm: MainViewModel): String {
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val runId = obj(core.recipeRunViewJson()).getValue("runId").jsonPrimitive.content
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertEquals(22f, remaining(vm))
        VmHarness.onMain("redo prior actual owner") { controller.recipeRunnerAction(runId, "s_shot0000", "redo", 13_100, 113_100) }
        waitWork(controller)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 14_000uL)
        core.reset()
        val unseen = pull(vm, 15_000uL, 12_000uL, frame = 4)
        assertNotNull(captureOf(unseen))
        assertEquals("session", core.recipePendingKind())
        return unseen
    }

    /** Something waits in the inbox (or an older version's journal): it fences writers. */
    private fun pending() = coffee.crema.history.recipeCapturePending(VmHarness.app().filesDir)

    @Test fun `an unowned head's row and debit survive a journal rename failure and a process restart`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val unseen = unownedBehindRelease(vm)
        var frozen: String? = null
        SafeFile.beforeRename = { if (recording(it) && "unowned" in progressOf(it)) {
            frozen = it.readText(); throw IOException("synthetic unowned journal rename failure")
        } }
        VmHarness.deliverCoreOutput(vm, unseen)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        assertTrue(controller.recipeWaits)
        assertNull(core.recipePendingKind(), "the unowned head was destructively taken")
        assertEquals(22f, remaining(vm), "nothing debited before the receipt")
        assertEquals(1, VmHarness.rows(vm).size)
        // Kill: the in-memory head and the native core are gone.
        SafeFile.beforeRename = {}
        VmHarness.end(viewModels)
        val rebuilt = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(rebuilt)
        val fresh = VmHarness.library(rebuilt)
        waitWork(fresh)
        // Boot recovery delivers the staged unowned shot, whatever the route (#1040 review 2).
        assertFalse(fresh.recipeWaits)
        assertFalse(pending())
        val unowned = obj(assertNotNull(frozen)).getValue("progress").jsonObject.getValue("unowned").jsonObject
        val rowRaw = unowned.getValue("rowJson").jsonPrimitive.content
        val rowId = obj(rowRaw).getValue("id").jsonPrimitive.content
        val landed = obj(assertNotNull(fresh.historyStoreForTest.truthRowJsonForTest(rowId)))
        assertEquals(JsonObject(obj(rowRaw) - "debitNow"), JsonObject(landed - "bagDebit"))
        assertNull(VmHarness.rows(rebuilt).single { it.id == rowId }.run, "the unowned shot belongs to no run")
        val taken = landed.getValue("bagDebit").jsonPrimitive.content.toFloat()
        assertTrue(taken > 0f)
        VmHarness.idleUntil("the bag") { remaining(rebuilt) != 22f }
        assertEquals(22f - taken, remaining(rebuilt), "exactly its own debit")
        // A kill after both landed but before retirement replays the same item: nothing changes.
        VmHarness.end(viewModels)
        // Its inbox entry, as recorded, back in place.
        val entryId = obj(obj(assertNotNull(frozen)).getValue("entry").jsonPrimitive.content).getValue("id").jsonPrimitive.content
        File(VmHarness.app().filesDir, "${coffee.crema.history.RecipeCaptureInbox.DIR_NAME}/%020d-%s.json".format(1, entryId))
            .apply { parentFile!!.mkdirs() }.writeText(assertNotNull(frozen))
        val replayed = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(replayed)
        val again = VmHarness.library(replayed)
        // Boot recovery replays the delivered unowned shot.
        assertFalse(again.recipeWaits)
        assertFalse(pending())
        assertEquals(22f - taken, remaining(replayed), "no second debit")
        assertEquals(landed, obj(assertNotNull(again.historyStoreForTest.truthRowJsonForTest(rowId))))
        assertEquals(2, VmHarness.rows(replayed).size)
    }

    @Test fun `a claimless completion while a drain cut holds the writer is journaled, not lost`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val firstOut = pull(vm, 1_000uL, 12_000uL, frame = 3)
        var claimless: String? = null
        controller.beforeRecipeCutReleaseForTest = {
            controller.beforeRecipeCutReleaseForTest = null
            assertNull(core.recipePendingKind())
            assertTrue(controller.recipeWaits)
            // A reconnect mid-pour with nothing queued natively: the claimless
            // completion still gets its own identity, never the ordinary slot.
            core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 14_000uL)
            core.reset()
            val out = pull(vm, 15_000uL, 12_000uL, frame = 4).also { claimless = it }
            assertNotNull(captureOf(out))
            VmHarness.deliverCoreOutput(vm, out)
            VmHarness.drainCoreLane(vm)
        }
        VmHarness.deliverCoreOutput(vm, firstOut)
        VmHarness.drainCoreLane(vm)
        VmHarness.idleUntil("the claimless shot's row") { VmHarness.rows(vm).size == 2 && controller.recipeDrainIdleForTest }
        assertNotNull(claimless)
        assertFalse(controller.recipeWaits)
        assertFalse(pending())
        val plain = VmHarness.rows(vm).single { it.run == null }
        val plainShot = VmHarness.whole(vm, plain.id)
        assertEquals(4, plainShot.samples.single().frameNumber)
        assertNotNull(controller.historyStoreForTest.truthRowJsonForTest(plain.id))
        assertEquals(22f - assertNotNull(plainShot.bagDebitG), remaining(vm), "its own debit, after the attributed one")
    }

    /** The pre-activation residual: before any recipe is armed, claimless
     * shot A's cut fails and blocks the consumer. Shots B and C complete
     * meanwhile. Each carries its own native identity, so C never replaces
     * B in the core's one-shot ordinary slot; the retry persists all three. */
    @Test fun `shots completing while the consumer is blocked on a failed cut all persist`() {
        val vm = setup(arm = false)
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        assertFalse(core.recipeAttributedActive())
        val written = mutableListOf<String>()
        SafeFile.beforeRename = { if (recording(it)) {
            written += it.readText(); throw IOException("synthetic unowned journal rename failure")
        } }
        val first = pull(vm, 1_000uL, 12_000uL, frame = 3)
        assertNotNull(captureOf(first), "a claimless completion with nothing queued still names its own head")
        VmHarness.deliverCoreOutput(vm, first)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        assertTrue(controller.recipeWaits)
        assertEquals(1, written.size)
        for ((at, frame) in listOf(14_000uL to 4.toByte(), 27_000uL to 5.toByte())) {
            val later = pull(vm, at, 12_000uL, frame = frame)
            assertNotNull(captureOf(later))
            VmHarness.deliverCoreOutput(vm, later)
            VmHarness.drainCoreLane(vm)
        }
        waitWork(controller)
        assertEquals(1, written.size, "no round runs past the failed one without the explicit retry")
        assertNull(core.recipePendingKind(), "every completion is stored, none only in memory")
        assertEquals(listOf("unowned", "unowned", "unowned"), controller.recipeInboxKindsForTest)
        assertEquals(0, controller.recipeContextCountForTest)
        assertTrue(VmHarness.rows(vm).isEmpty())
        SafeFile.beforeRename = {}
        controller.retryRecipeCompletionForTest(140_000)
        waitWork(controller)
        assertFalse(controller.recipeWaits)
        assertNull(core.recipePendingKind())
        assertEquals(0, controller.recipeContextCountForTest)
        assertFalse(pending())
        val rows = VmHarness.rows(vm)
        assertTrue(rows.all { it.run == null })
        assertEquals(setOf(3, 4, 5), rows.map { VmHarness.whole(vm, it.id).samples.single().frameNumber }.toSet())
        rows.forEach { assertNotNull(controller.historyStoreForTest.truthRowJsonForTest(it.id)) }
    }

    @Test fun `shots queued behind a blocked consumer survive a process kill`() {
        val vm = setup(arm = false)
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val before = assertNotNull(remaining(vm))
        SafeFile.beforeRename = { if (recording(it)) throw IOException("synthetic unowned journal rename failure") }
        // A's cut fails; B and C complete behind it through the real ingress.
        for ((at, frame) in listOf(1_000uL to 3.toByte(), 14_000uL to 4.toByte(), 27_000uL to 5.toByte())) {
            val done = pull(vm, at, 12_000uL, frame = frame)
            assertNotNull(captureOf(done))
            VmHarness.deliverCoreOutput(vm, done)
            VmHarness.drainCoreLane(vm)
            waitWork(controller)
        }
        assertTrue(controller.recipeWaits)
        assertNull(core.recipePendingKind())
        assertEquals(listOf("unowned", "unowned", "unowned"), controller.recipeInboxKindsForTest)
        assertTrue(VmHarness.rows(vm).isEmpty())
        // Kill before any retry: the native core and every in-memory head are gone.
        SafeFile.beforeRename = {}
        VmHarness.end(viewModels)
        val rebuilt = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(rebuilt)
        val fresh = VmHarness.library(rebuilt)
        waitWork(fresh)
        assertFalse(fresh.recipeWaits)
        assertFalse(pending())
        assertTrue(fresh.recipeInboxKindsForTest.isEmpty())
        val rows = VmHarness.rows(rebuilt)
        assertEquals(setOf(3, 4, 5), rows.map { VmHarness.whole(rebuilt, it.id).samples.single().frameNumber }.toSet())
        assertTrue(rows.all { it.run == null })
        val taken = rows.sumOf { row ->
            obj(assertNotNull(fresh.historyStoreForTest.truthRowJsonForTest(row.id))).getValue("bagDebit").jsonPrimitive.content.toDouble()
        }
        assertTrue(taken > 0.0)
        assertEquals(before - taken.toFloat(), assertNotNull(remaining(rebuilt)), 0.001f, "each shot debited once")
    }

    @Test fun `an aborted unowned pull debits its bag and never blocks the shots after it`() {
        val vm = setup(arm = false)
        val controller = VmHarness.library(vm)
        val before = assertNotNull(remaining(vm))
        // A short pull is aborted: its delivery has no row (JSON null), only its debit.
        val aborted = pull(vm, 1_000uL, 2_000uL, frame = 3)
        assertEquals("DiscardAborted", obj(aborted).getValue("events").jsonArray
            .single { it.jsonObject.getValue("type").jsonPrimitive.content == "ShotCompleted" }
            .jsonObject.getValue("content").jsonObject.getValue("disposition").jsonPrimitive.content)
        for ((done, _) in listOf(aborted to 3, pull(vm, 14_000uL, 12_000uL, frame = 4) to 4, pull(vm, 27_000uL, 12_000uL, frame = 5) to 5)) {
            VmHarness.deliverCoreOutput(vm, done)
            VmHarness.drainCoreLane(vm)
            waitWork(controller)
        }
        assertFalse(controller.recipeWaits)
        assertTrue(controller.recipeInboxKindsForTest.isEmpty())
        val rows = VmHarness.rows(vm)
        assertEquals(setOf(4, 5), rows.map { VmHarness.whole(vm, it.id).samples.single().frameNumber }.toSet())
        val kept = rows.sumOf { row ->
            obj(assertNotNull(controller.historyStoreForTest.truthRowJsonForTest(row.id))).getValue("bagDebit").jsonPrimitive.content.toDouble()
        }
        assertTrue(assertNotNull(remaining(vm)) < before - kept.toFloat(), "the aborted pull's ground coffee is debited too")
    }

    @Test fun `a completion signalled while a failed round blocks waits for the retry`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val written = mutableListOf<String>()
        SafeFile.beforeRename = { if (recording(it)) {
            written += it.readText(); throw IOException("synthetic physical journal rename failure")
        } }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertTrue(controller.recipeWaits)
        assertEquals(1, written.size)
        // A later completion signals the consumer; it stays blocked.
        val later = pull(vm, 14_000uL, 12_000uL, frame = 6)
        VmHarness.deliverCoreOutput(vm, later)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        assertEquals(1, written.size, "a signal delivers nothing past a failed round before the retry")
        assertNull(core.recipePendingKind())
        // The blocked first shot and the later one, both stored durably.
        assertEquals(listOf("shot", "shot"), controller.recipeInboxKindsForTest)
        assertEquals(0, controller.recipeContextCountForTest)
        assertTrue(VmHarness.rows(vm).isEmpty())
        SafeFile.beforeRename = {}
        controller.retryRecipeCompletionForTest(127_000)
        waitWork(controller)
        assertFalse(controller.recipeWaits)
        assertNull(core.recipePendingKind())
        assertEquals(0, controller.recipeContextCountForTest)
        assertEquals(setOf("s_shot0000", "s_shot0001"), VmHarness.rows(vm).map { stepOf(it) }.toSet())
    }

    @Test fun `a signal during a round is kept for the one consumer, never a second concurrent round`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val firstOut = pull(vm, 1_000uL, 12_000uL, frame = 3)
        val secondOut = pull(vm, 14_000uL, 12_000uL, frame = 6)
        var maxRounds = 0
        var signalled = false
        SafeFile.beforeRename = { if (recording(it) && !signalled) {
            signalled = true
            // Inside the first round's cut, off the main thread: the second
            // completion's producer signals while the round runs. The main
            // looper stays free meanwhile, so another consumer could start.
            VmHarness.deliverCoreOutput(vm, secondOut)
            VmHarness.drainCoreLane(vm)
            // The signal is out. A second consumer would start on the main
            // looper: once it has run what was queued there, a few hops
            // deep, any such round has begun.
            val main = android.os.Handler(android.os.Looper.getMainLooper())
            repeat(3) {
                val ran = java.util.concurrent.CountDownLatch(1)
                main.post { maxRounds = maxOf(maxRounds, controller.recipeRoundsInFlightForTest); ran.countDown() }
                check(ran.await(10, java.util.concurrent.TimeUnit.SECONDS)) { "the main looper never ran" }
                maxRounds = maxOf(maxRounds, controller.recipeRoundsInFlightForTest)
            }
        } }
        VmHarness.deliverCoreOutput(vm, firstOut)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        SafeFile.beforeRename = {}
        assertTrue(signalled)
        assertEquals(1, maxRounds, "one consumer: no second round runs alongside the first")
        assertNull(core.recipePendingKind())
        assertEquals(0, controller.recipeContextCountForTest)
        assertEquals(setOf("s_shot0000", "s_shot0001"), VmHarness.rows(vm).map { stepOf(it) }.toSet())
    }

    @Test fun `closing the route stores what it saw and retires its attribution`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        assertTrue(core.recipeAttributedActive())
        // A completion the route saw but had not yet delivered.
        val seen = pull(vm, 1_000uL, 12_000uL, frame = 3)
        VmHarness.library(vm).captureCompletedShot(12_000L, 0f, null, null, now = 113_000L, shotId = "shot:caller-id",
            disposition = ShotDisposition.Record, sampleCount = 1u, recipeCapture = assertNotNull(captureOf(seen)))
        controller.closeRecipeRoute()
        assertFalse(core.recipeAttributedActive())
        assertNull(core.recipePendingKind())
        assertTrue(controller.recipeInboxKindsForTest.isNotEmpty(), "the seen completion waits in the inbox for the next route")
        // Later completions take the ordinary path, not a queue nobody drains.
        val later = pull(vm, 20_000uL, 12_000uL, frame = 4)
        assertNull(captureOf(later))
        assertNull(core.recipePendingKind())
    }

    @Test fun `the drain consumer runs with the route and stops when it closes`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val consumer = assertNotNull(controller.recipeConsumerForTest)
        assertTrue(consumer.isActive)
        controller.closeRecipeRoute()
        VmHarness.idleUntil("the consumer stops") { consumer.isCompleted }
    }

    @Test fun `an unreadable journal an older version left fences writers and is never overwritten`() {
        val bean = newBean("Example bag", null, null, null, 1).copy(id = bagId, remaining = 40f, bagSize = 40f)
        File(VmHarness.app().filesDir, LibraryStore.FILE_NAME).writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(beans = listOf(bean), activeBeanId = bagId)))
        val legacy = File(VmHarness.app().filesDir, coffee.crema.history.LegacyRecipeJournal.FILE_NAME)
        val envelope = """{"tab":"android-unowned:example","seq":1,"atMs":1,"unowned":{"rowJson":null,"debit":null}}"""
        legacy.writeText(envelope)
        legacy.setReadable(false)
        assumeFalse("needs a file this user can't read", legacy.canRead())
        try {
            assertFails { coffee.crema.history.LegacyRecipeJournal.read(VmHarness.app().filesDir) }
            val vm = VmHarness.build(viewModels)
            VmHarness.awaitStartupLoaded(vm)
            val controller = VmHarness.library(vm)
            assertTrue(controller.recipeWaits, "an unreadable journal is not an absent one")
            assertFails { VmHarness.onMain("recovery refuses an unreadable journal") { controller.enableRecipeRoute(0, 100_000) } }
            assertTrue(controller.recipeWaits)
        } finally {
            legacy.setReadable(true)
        }
        assertEquals(envelope, legacy.readText(), "the only durable receipt was not overwritten")
        assertTrue(pending())
    }

    @Test fun `an unowned shot's fallback dose is the one frozen at its completion`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val unseen = unownedBehindRelease(vm)
        val completionDose = VmHarness.ownState(vm).let { s -> s.profiles.first { it.id == s.activeProfileId }.dose }
        // The release's first delivery fails, so the unowned head is prepared only later.
        SafeFile.beforeRename = { if (recording(it) && "commit" in progressOf(it)) {
            throw IOException("synthetic rowless rename failure")
        } }
        VmHarness.deliverCoreOutput(vm, unseen)
        VmHarness.drainCoreLane(vm)
        waitWork(controller)
        assertTrue(controller.recipeWaits)
        assertEquals(listOf("session", "unowned", "session"), controller.recipeInboxKindsForTest,
            "the completion waits behind the release, its checkpoint behind it")
        // The profile's dose is edited while the completion waits.
        controller.updateUiForTest { s -> s.copy(profiles = s.profiles.map { if (it.id == s.activeProfileId) it.copy(dose = completionDose + 3f) else it }) }
        var unownedRaw: String? = null
        SafeFile.beforeRename = { if (recording(it) && "unowned" in progressOf(it)) unownedRaw = it.readText() }
        controller.retryRecipeCompletionForTest(130_000)
        waitWork(controller)
        SafeFile.beforeRename = {}
        assertFalse(controller.recipeWaits)
        assertNull(core.recipePendingKind())
        val unowned = obj(assertNotNull(unownedRaw)).getValue("progress").jsonObject.getValue("unowned").jsonObject
        val rowRaw = unowned.getValue("rowJson").jsonPrimitive.content
        assertTrue(obj(rowRaw)["metadata"]?.jsonObject?.get("dose").let { it == null || it == JsonNull }, "no native recorded dose: the fallback applies")
        assertEquals(completionDose, unowned.getValue("present").jsonObject.getValue("doseG").jsonPrimitive.content.toFloat())
        assertEquals(completionDose, obj(rowRaw).getValue("debitNow").jsonObject.getValue("doseG").jsonPrimitive.content.toFloat())
        assertEquals(22f - completionDose, remaining(vm))
    }

    private fun backupLines(bytes: ByteArray): List<JsonObject> {
        var jsonl: String? = null
        java.util.zip.ZipInputStream(bytes.inputStream()).use { z ->
            while (true) {
                val e = z.nextEntry ?: break
                if (e.name == "backup.jsonl") jsonl = z.readBytes().decodeToString()
            }
        }
        return assertNotNull(jsonl).lines().filter { it.isNotBlank() }.map(::obj)
    }

    private fun localState(vm: MainViewModel) = VmHarness.onMain("the local state") {
        VmHarness.library(vm).restoreSink(
            LibraryController.RestoreDeps(
                machineBusy = { false },
                totalLitres = { 0.0 },
                restoreRecipes = { _, _, _, _, _ -> error("read only") },
                restoreSettings = { error("read only") },
                restoreMaintenance = { error("read only") },
            ),
        ).localState()
    }

    /** X62, X66: Start on the water step goes while the espresso before it is
     *  still being saved (the store held), its completion [delivered] to the
     *  shell or still on its way. The espresso lands with its own step and
     *  run, the water on its own step. */
    private fun startBehindUnsavedShot(delivered: Boolean) {
        val vm = setup(stepCount = 1, after = """,{"id":"s_water001","kind":"water","amount":{"mode":"grams","value":120}}""")
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val runId = obj(core.recipeRunViewJson()).getValue("runId").jsonPrimitive.content
        // What the route's opening and the run queued is written first: the espresso is the first to wait.
        VmHarness.idleUntil("the run saved") { controller.recipeInboxKindsForTest.isEmpty() && controller.recipeDrainIdleForTest }
        val shot = pull(vm, 1_000uL, 12_000uL)
        VmHarness.idleUntil("the store is free to hold") { coffee.crema.persist.StoreLock.mutex.tryLock() }
        try {
            if (delivered) {
                VmHarness.deliverCoreOutput(vm, shot)
                VmHarness.drainCoreLane(vm)
                // Both on disk while the store is held: the shot, and the run's own change behind it.
                var inbox = emptyList<String>()
                runCatching { VmHarness.idleUntil("the inbox") { controller.recipeInboxKindsForTest.also { inbox = it } == listOf("shot", "session") } }
                assertEquals(listOf("shot", "session"), inbox, "the espresso queued for saving")
            } else assertEquals("shot", core.recipePendingKind(), "the espresso's completion is on its way")
            val answer = VmHarness.onMain("Start on the water step") { controller.recipeStartMachine(runId, "s_water001", 14_000, 114_000) { null } }
            assertNull(answer["refused"], "$answer")
            VmHarness.deliverCoreOutput(vm, answer.getValue("output").toString())
            VmHarness.deliverCoreOutput(vm, core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(6, 5), 15_000uL))
            VmHarness.deliverCoreOutput(vm, core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 30_000uL))
            if (!delivered) VmHarness.deliverCoreOutput(vm, shot)
            VmHarness.drainCoreLane(vm)
            assertTrue(VmHarness.rows(vm).isEmpty(), "nothing is saved yet")
        } finally {
            coffee.crema.persist.StoreLock.mutex.unlock()
        }
        VmHarness.idleUntil("all written") { controller.recipeInputSettled && controller.recipeDrainIdleForTest }
        val row = VmHarness.rows(vm).single()
        assertEquals("s_shot0000", stepOf(row), "the espresso keeps its own step")
        assertEquals(runId, assertNotNull(row.run).jsonObject.getValue("runId").jsonPrimitive.content, "and its own run")
        val saved = obj(VmHarness.onMain("the run") { controller.runsJson(listOf(runId)) }.single())
        val parts = saved.getValue("parts").jsonArray.map { it.jsonObject }
        fun part(i: Int, key: String) = parts[i].getValue(key).jsonPrimitive.content
        assertEquals(listOf("shot" to "s_shot0000", "water" to "s_water001"), parts.indices.map { part(it, "kind") to part(it, "stepId") })
        assertEquals(row.id, part(0, "shotId"), "the shot part is the espresso")
        assertEquals(listOf("done", "done"), parts.indices.map { part(it, "status") })
    }

    @Test fun `a Start while the espresso's completion is on its way loses nothing`() = startBehindUnsavedShot(delivered = false)

    @Test fun `a Start while the espresso waits to be saved loses nothing`() = startBehindUnsavedShot(delivered = true)

    /** #1040 review 3: a full inbox refuses the next head, which waits in
     * the core; the retry delivers first, then takes the head that waited,
     * until neither moves. */
    @Test fun `a full inbox delivers first and then takes the head that waited`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        controller.setRecipeInboxCapacityForTest(1)
        SafeFile.beforeRename = { if (recording(it)) throw IOException("synthetic journal rename failure") }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertTrue(controller.recipeWaits)
        assertEquals(listOf("shot"), controller.recipeInboxKindsForTest)
        val second = pull(vm, 14_000uL, 12_000uL, frame = 6)
        controller.captureCompletedShot(12_000L, 0f, null, null, now = 126_000L, shotId = "shot:caller-id",
            disposition = ShotDisposition.Record, sampleCount = 1u, recipeCapture = assertNotNull(captureOf(second)))
        waitWork(controller)
        assertEquals("shot", core.recipePendingKind(), "the full inbox leaves the head in the core")
        assertEquals(listOf("shot"), controller.recipeInboxKindsForTest)
        SafeFile.beforeRename = {}
        controller.retryRecipeCompletionForTest(130_000)
        waitWork(controller)
        assertNull(core.recipePendingKind(), "taken once the inbox had room")
        assertTrue(controller.recipeInboxKindsForTest.isEmpty())
        assertFalse(controller.recipeWaits)
        assertEquals(setOf("s_shot0000", "s_shot0001"), VmHarness.rows(vm).map { stepOf(it) }.toSet())
    }

    /** #1047 R2: a round that leaves a head in the core (its intake failed)
     * keeps the one fence closed: no ordinary bag edit, no ordinary edit of
     * a stored history row, and a delete waits. Once the head lands, all of
     * them go through again. */
    @Test fun `a head still held after a round keeps ordinary writers out until it lands`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertFalse(controller.recipeWaits)
        val first = VmHarness.rows(vm).single()
        val history = controller.historyStoreForTest
        val ordinary = "shot:ordinary-example"
        kotlinx.coroutines.runBlocking {
            assertTrue(history.save(listOf(coffee.crema.history.StoredShot(id = ordinary, completedAtMs = 50_000, durationMs = 30_000))))
        }
        val inboxDir = File(VmHarness.app().filesDir, RecipeCaptureInbox.DIR_NAME)
        SafeFile.beforeRename = { if (it.parentFile == inboxDir) throw IOException("synthetic inbox write failure") }
        val second = pull(vm, 14_000uL, 12_000uL, frame = 6)
        controller.captureCompletedShot(12_000L, 0f, null, null, now = 126_000L, shotId = "shot:caller-id",
            disposition = ShotDisposition.Record, sampleCount = 1u, recipeCapture = assertNotNull(captureOf(second)))
        waitWork(controller)
        assertEquals("shot", core.recipePendingKind(), "the failed write leaves the head in the core")
        assertTrue(controller.recipeInboxKindsForTest.isEmpty())
        assertTrue(controller.recipeWaits, "the head still waits")
        val was = history.truthRowJsonForTest(ordinary)
        assertNotNull(history.update(ordinary) { it.copy(pinned = true) }, "an edit of a stored row is kept in memory")
        assertFalse(kotlinx.coroutines.runBlocking { history.flush() })
        assertEquals(was, history.truthRowJsonForTest(ordinary), "and not written while a shot waits")
        // The delete is past its ledger and the list's save, and waits for the
        // capture to land: it watches the store's recipe cuts.
        val cuts = coffee.crema.history.HistoryStore::class.java.getDeclaredField("recipeCuts")
            .apply { isAccessible = true }.get(history) as kotlinx.coroutines.flow.MutableStateFlow<*>
        val watching = cuts.subscriptionCount.value
        val listSaved = java.util.concurrent.atomic.AtomicBoolean(false)
        controller.deleteSavedForTest = { listSaved.set(true) }
        val delete = controller.deleteShot(first.id)
        VmHarness.idleUntil("the delete waiting for the capture") { listSaved.get() && cuts.subscriptionCount.value > watching }
        controller.deleteSavedForTest = {}
        assertFalse(delete.isCompleted, "the delete waits for the capture")
        assertNotNull(history.truthRowJsonForTest(first.id), "its row is still in the store")
        SafeFile.beforeRename = {}
        controller.retryRecipeCompletionForTest(130_000)
        waitWork(controller)
        VmHarness.idleUntil("the delete") { delete.isCompleted }
        assertNull(history.truthRowJsonForTest(first.id))
        assertNull(core.recipePendingKind())
        assertFalse(controller.recipeWaits)
        VmHarness.idleUntil("the edit") { history.truthRowJsonForTest(ordinary) != was }
        assertEquals(listOf("s_shot0001"), VmHarness.rows(vm).filter { it.id != ordinary }.map { stepOf(it) })
    }

    /** #1034: the shot edit sheet's Save on a recipe-captured row goes
     * through the native patch, like a rating edit: the annotations land in
     * the raw row's metadata and nothing else of it changes. Its recorded
     * facts (here the dose) have no native writer, so that Save is refused
     * and the row stays as it was. */
    @Test fun `the shot edit sheet saves a recipe shot's annotations through the native patch`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        val row = VmHarness.rows(vm).single()
        assertTrue(controller.historyStoreForTest.isRecipeRow(row.id))
        val raw = obj(assertNotNull(controller.historyStoreForTest.truthRowJsonForTest(row.id)))
        vm.editShot(row.id) { it.copy(rating = 5, notes = "Example sheet note") }
        val history = controller.historyStoreForTest
        assertEquals(coffee.crema.history.ShotSaveResult.Saved, VmHarness.onMain("the save") { vm.saveShotEditsNow(row.id) })
        assertNull(vm.shotEdits.draftFor(row.id), "saved: the draft goes")
        VmHarness.idleUntil("the save's write") { obj(assertNotNull(history.truthRowJsonForTest(row.id))) != raw }
        val patched = obj(assertNotNull(controller.historyStoreForTest.truthRowJsonForTest(row.id)))
        assertEquals(raw - "metadata", patched - "metadata", "only the metadata changed")
        assertEquals("Example sheet note", patched.getValue("metadata").jsonObject.getValue("notes").jsonPrimitive.content)
        assertEquals(5, VmHarness.rows(vm).single().rating)
        assertEquals(22f, remaining(vm), "no bag moved")

        vm.editShotDose(VmHarness.rows(vm).single(), 20f)
        assertEquals(coffee.crema.history.ShotSaveResult.Refused, VmHarness.onMain("the dose save") { vm.saveShotEditsNow(row.id) })
        waitWork(controller)
        assertEquals(patched, obj(assertNotNull(controller.historyStoreForTest.truthRowJsonForTest(row.id))), "the recorded dose stays")
        assertEquals(22f, remaining(vm))
        assertTrue(vm.ui.value.userMessages.any { it.contains("recipe shot") }, "${vm.ui.value.userMessages}")
    }

    /** #1086: a session that boots the facade on a history holding recipe
     * shots (a paired remote, the build switch off) has no route open. A
     * recipe shot's notes and rating still go through its native patch: the
     * flat update refuses the row, and the sheet took that as Unchanged and
     * dropped the typed draft. */
    @Test fun `a recipe shot's annotations save with the route closed`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val history = controller.historyStoreForTest
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        val row = VmHarness.rows(vm).single()
        VmHarness.onMain("close the route") { controller.closeRecipeRoute() }
        assertTrue(history.isRecipeRow(row.id))
        vm.editShot(row.id) { it.copy(notes = "Example closed-route note") }
        assertEquals(coffee.crema.history.ShotSaveResult.Saved, VmHarness.onMain("the save") { vm.saveShotEditsNow(row.id) })
        assertNull(vm.shotEdits.draftFor(row.id), "saved: the draft goes")
        VmHarness.idleUntil("the save's write") { "Example closed-route note" in assertNotNull(history.truthRowJsonForTest(row.id)) }
        val patched = obj(assertNotNull(history.truthRowJsonForTest(row.id)))
        assertEquals("Example closed-route note", patched.getValue("metadata").jsonObject.getValue("notes").jsonPrimitive.content)
        VmHarness.onMain("a rating from the list") { controller.updateShot(row.id, 4, "Example closed-route note") }
        VmHarness.idleUntil("the rating's native patch") { controller.recipeWorkForTest?.isCompleted != false }
        assertEquals("4", obj(assertNotNull(history.truthRowJsonForTest(row.id))).getValue("metadata").jsonObject.getValue("rating").jsonPrimitive.content)
        assertEquals(4, VmHarness.rows(vm).single().rating)
    }

    /** #1096 review: a quick rating hands over the notes the list showed. A
     * Save next to it keeps its notes: the rating changes only itself. */
    @Test fun `a quick rating never puts back notes a Save landed meanwhile`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val history = controller.historyStoreForTest
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        val row = VmHarness.rows(vm).single()
        vm.editShot(row.id) { it.copy(notes = "Example first note") }
        assertEquals(coffee.crema.history.ShotSaveResult.Saved, VmHarness.onMain("the first save") { vm.saveShotEditsNow(row.id) })
        VmHarness.onMain("a rating from the list") { controller.updateShot(row.id, 4, "Example first note") }
        vm.editShot(row.id) { it.copy(notes = "Example second note") }
        assertEquals(coffee.crema.history.ShotSaveResult.Saved, VmHarness.onMain("the Save right after") { vm.saveShotEditsNow(row.id) })
        VmHarness.idleUntil("both written") { assertNotNull(history.truthRowJsonForTest(row.id)).let { "Example second note" in it && "\"rating\"" in it } }
        val metadata = obj(assertNotNull(history.truthRowJsonForTest(row.id))).getValue("metadata").jsonObject
        assertEquals("Example second note", metadata.getValue("notes").jsonPrimitive.content)
        assertEquals("4", metadata.getValue("rating").jsonPrimitive.content)
    }

    private fun journal(): String = File(VmHarness.app().filesDir, coffee.crema.history.HistoryStore.SQLITE_DIR).walk()
        .filter { it.isFile && it.name == coffee.crema.history.Stage2Files.PENDING_NAME }.joinToString("") { it.readText() }

    /** A recipe's shot and an ordinary one stored, and a second recipe shot whose write fails: what waits. */
    private fun shotsBehindAFailedWrite(
        vm: MainViewModel, ofOrdinary: (coffee.crema.history.StoredShot) -> coffee.crema.history.StoredShot = { it },
    ): Pair<String, String> {
        val controller = VmHarness.library(vm)
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        val captured = VmHarness.rows(vm).single().id
        val ordinary = "shot:ordinary-example"
        VmHarness.onMain("an ordinary shot") {
            controller.historyStoreForTest.save(listOf(ofOrdinary(coffee.crema.history.StoredShot(id = ordinary, completedAtMs = 50_000, durationMs = 30_000, doseG = 18f))))
        }
        SafeFile.beforeRename = { if (recording(it)) throw IOException("synthetic write failure") }
        finish(vm, 20_000uL, 12_000uL, ShotDisposition.Record)
        assertTrue(controller.historyStoreForTest.recipeBacklog(), "a recipe shot waits")
        return captured to ordinary
    }

    /** Every kind of edit of the two shots, as the app makes them. */
    private fun editBoth(vm: MainViewModel, captured: String, ordinary: String) {
        val controller = VmHarness.library(vm)
        VmHarness.onMain("the edits") {
            for (id in listOf(captured, ordinary)) {
                controller.updateShot(id, 4, "")
                controller.setShotNextPlan(id, "Example plan")
                controller.setShotPinned(id, true)
                controller.markShotSynced(id, "vis-$id")
            }
        }
        for (id in listOf(captured, ordinary)) {
            vm.editShot(id) { it.copy(notes = "Example note") }
            assertEquals(coffee.crema.history.ShotSaveResult.Saved, VmHarness.onMain("Save") { vm.saveShotEditsNow(id) })
        }
    }

    private fun assertEdited(row: coffee.crema.history.ShotRow?, what: String) {
        assertNotNull(row, what)
        assertEquals(listOf(4, "Example note", "Example plan", true, "vis-${row.id}"),
            listOf(row.rating, row.notes, row.nextPlan, row.pinned, row.visualizerId), what)
    }

    private fun stored(vm: MainViewModel, id: String) = assertNotNull(VmHarness.library(vm).historyStoreForTest.truthRowJsonForTest(id))

    private fun awaitWritten(vm: MainViewModel, vararg ids: String) {
        for (id in ids) VmHarness.idleUntil("$id's edits written") {
            stored(vm, id).let { raw -> listOf("Example note", "Example plan", "vis-$id", "\"pinned\":true").all { it in raw } }
        }
    }

    @Test fun `edits made while saves fail show at once and are written once a recipe entry is`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val (captured, ordinary) = shotsBehindAFailedWrite(vm)
        val before = listOf(captured, ordinary).map { stored(vm, it) }
        editBoth(vm, captured, ordinary)
        for (id in listOf(captured, ordinary)) assertEdited(controller.findShot(id), "shown")
        VmHarness.idleUntil("both in the journal") { journal().let { "vis-$captured" in it && "vis-$ordinary" in it } }
        assertEquals(before, listOf(captured, ordinary).map { stored(vm, it) }, "not written past the entry")
        assertTrue(controller.historyUnsaved.isEmpty(), "waiting its turn isn't a failed save")
        SafeFile.beforeRename = {}
        controller.retryRecipeCompletionForTest(140_000)
        waitWork(controller)
        awaitWritten(vm, captured, ordinary)
        for (id in listOf(captured, ordinary)) assertEdited(controller.findShot(id), "after")
        VmHarness.idleUntil("the journal retired") { journal().isEmpty() }
        assertEquals(4f, remaining(vm), "each recipe shot took its dose once")
    }

    @Test fun `edits made while saves fail outlive a kill`() {
        val vm = setup()
        val (captured, ordinary) = shotsBehindAFailedWrite(vm)
        editBoth(vm, captured, ordinary)
        VmHarness.idleUntil("both in the journal") { journal().let { j -> listOf(captured, ordinary).all { id -> j.lines().any { id in it && "Example note" in it } } } }
        VmHarness.end(viewModels)
        // Still failing at the next start: the edits show, and still wait.
        val second = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(second)
        val controller = VmHarness.library(second)
        assertTrue(controller.historyStoreForTest.recipeBacklog())
        for (id in listOf(captured, ordinary)) {
            assertEdited(controller.findShot(id), "shown after the kill")
            assertFalse("Example note" in stored(second, id), "not written past the entry")
        }
        VmHarness.end(viewModels)
        // The start after that writes the entry, then the edits.
        SafeFile.beforeRename = {}
        val third = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(third)
        awaitWritten(third, captured, ordinary)
        for (id in listOf(captured, ordinary)) assertEdited(VmHarness.library(third).findShot(id), "after")
    }

    @Test fun `an edit the journal can't take either while saves fail is said to be unsaved`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val (captured, _) = shotsBehindAFailedWrite(vm)
        val file = File(File(VmHarness.app().filesDir, coffee.crema.history.HistoryStore.SQLITE_DIR), coffee.crema.history.Stage2Files.PENDING_NAME)
        assertTrue(file.mkdirs(), "nothing can be appended to it")
        VmHarness.onMain("a rating") { controller.updateShot(captured, 4, "") }
        VmHarness.idleUntil("the banner") { vm.ui.value.historyUnsaved == setOf(captured) }
        assertTrue(file.delete())
        SafeFile.beforeRename = {}
        controller.retryRecipeCompletionForTest(140_000)
        waitWork(controller)
        VmHarness.idleUntil("written, and the banner gone") { "\"rating\"" in stored(vm, captured) && vm.ui.value.historyUnsaved.isEmpty() }
    }

    @Test fun `a new dose waits for the recipe shot ahead of it, and moves the bag once`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val (_, ordinary) = shotsBehindAFailedWrite(vm) {
            it.copy(bean = coffee.crema.core.ShotBean(beanId = bagId, name = "Example bag"), bagDebitG = 18f)
        }
        vm.editShotDose(assertNotNull(controller.findShot(ordinary)), 16f)
        val save = vm.saveShotEdits(ordinary)
        VmHarness.idle()
        assertFalse(save.isCompleted, "the bag is the waiting shot's first")
        SafeFile.beforeRename = {}
        controller.retryRecipeCompletionForTest(140_000)
        VmHarness.idleUntil("the save") { VmHarness.advance(20); save.isCompleted }
        assertEquals(16f, assertNotNull(controller.findShot(ordinary)).doseG)
        VmHarness.settleBags(vm)
        assertEquals(6f, remaining(vm), "two recipe shots out, two grams back")
    }

    /** #1059: a shot reaches the inbox with too little room left for its
     * delivery. Its delivery fails on space, releases the reserve and lands
     * on the second try, inbox entry kept meanwhile, so nothing fences Free
     * up space or a history delete; the delete then goes through. */
    @Test fun `a delivery that runs out of space releases the reserve and lets Free up space and deletes through`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val history = controller.historyStoreForTest
        assertTrue(controller.spaceReserveHeldForTest, "the route holds the reserve")
        val reserve = File(VmHarness.app().noBackupFilesDir, coffee.crema.history.SpaceReserve.FILE_NAME)
        val ordinary = "shot:ordinary-example"
        val other = "shot:ordinary-other"
        kotlinx.coroutines.runBlocking {
            assertTrue(history.save(listOf(ordinary, other).map { coffee.crema.history.StoredShot(id = it, completedAtMs = 50_000, durationMs = 30_000) }))
        }
        // The disk is full until the reserve goes: the journal's write fails
        // on space, torn (no staged copy survives it), so the retry must
        // prepare the shot again from its inbox entry.
        var failures = 0
        var inboxAtRetry: List<String>? = null
        SafeFile.beforeRename = { if (recording(it)) {
            if (reserve.exists()) {
                failures++
                it.delete()
                throw IOException("write failed: ENOSPC (No space left on device)")
            }
            if (inboxAtRetry == null) inboxAtRetry = controller.recipeInboxKindsForTest
        } }
        // Too little room left to write the reserve again after the delivery.
        coffee.crema.history.HistoryStore.freeSpaceForTest = { 4 * coffee.crema.history.StorageSpace.MB }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        // Only the first try failed: the second ran with the reserve gone.
        assertEquals(1, failures, "the first delivery failed on space")
        assertEquals(listOf("shot"), inboxAtRetry, "the inbox entry was kept for the retry")
        assertFalse(controller.spaceReserveHeldForTest, "no room to hold it again yet")
        assertFalse(history.recipeBacklog(), "the shot landed on the second try")
        assertFalse(controller.recipeWaits)
        assertTrue(controller.recipeInboxKindsForTest.isEmpty())
        assertEquals(listOf("s_shot0000"), VmHarness.rows(vm).filter { it.id != ordinary && it.id != other }.map { stepOf(it) })
        assertEquals(22f, remaining(vm), "exactly one debit")

        val plan = coffee.crema.history.FreeUpPlan(Long.MAX_VALUE, listOf(ordinary), 0, 0)
        // Free up space makes room: the reserve is held again (#1082 review).
        coffee.crema.history.HistoryStore.freeSpaceForTest = null
        val freed = VmHarness.onMain("Free up space") { controller.freeUpSpace(plan) }
        assertNull(freed.refused)
        assertEquals(1, freed.deleted)
        assertNull(history.truthRowJsonForTest(ordinary))
        VmHarness.idleUntil("the reserve written again") { controller.spaceReserveWork?.isCompleted != false && controller.spaceReserveHeldForTest }
        val delete = controller.deleteShot(other)
        VmHarness.idleUntil("the delete") { delete.isCompleted }
        assertNull(history.truthRowJsonForTest(other), "a history delete goes through too")
    }

    /** #1040 review 2: a completion only the inbox holds (a kill before its
     * journal item was staged) holds the history's writers, and the next start
     * delivers it. */
    @Test fun `an inbox-only backlog holds the history and is delivered at startup`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        SafeFile.beforeRename = { if (recording(it)) throw IOException("synthetic journal rename failure") }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertEquals(listOf("shot"), controller.recipeInboxKindsForTest)
        VmHarness.end(viewModels)
        SafeFile.beforeRename = {}
        assertTrue(pending())
        val rebuilt = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(rebuilt)
        val fresh = VmHarness.library(rebuilt)
        waitWork(fresh)
        assertFalse(fresh.recipeWaits)
        assertTrue(fresh.recipeInboxKindsForTest.isEmpty())
        assertFalse(pending())
        assertEquals("s_shot0000", stepOf(VmHarness.rows(rebuilt).single()))
        assertEquals(22f, remaining(rebuilt), "exactly one debit")
    }

    /** #1033 D: a backup is taken only at a capture boundary. While a capture
     * is pending none is made; once it lands, the shot and its bag's debit
     * are in the backup together. The failure outlives the restart, so the
     * boot recovery (#1040 review 2) is blocked too. */
    @Test fun `a backup waits for a pending capture and then holds the shot with its debit`() {
        val vm = setup()
        SafeFile.beforeRename = { if (recording(it)) throw IOException("synthetic physical journal rename failure") }
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        VmHarness.end(viewModels)
        val rebuilt = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(rebuilt)
        SafeFile.beforeRename = {}
        val fresh = VmHarness.library(rebuilt)
        assertTrue(fresh.recipeWaits)
        assertNull(VmHarness.backupBytes(rebuilt), "no backup while the capture is pending")
        assertTrue(rebuilt.ui.value.userMessages.any { it.startsWith("A recipe shot is still being saved") }, "${rebuilt.ui.value.userMessages}")
        VmHarness.onMain("recover the staged capture") { fresh.enableRecipeRoute(0, 120_000) }
        // The opened route's first checkpoint is written by its consumer.
        waitWork(fresh)
        assertFalse(fresh.recipeWaits)
        val lines = backupLines(assertNotNull(VmHarness.backupBytes(rebuilt)))
        val shotId = VmHarness.rows(rebuilt).single().id
        assertTrue(lines.any { it.toString().contains(shotId) }, "the captured shot is in the backup")
        val bean = lines.single { it.toString().contains(bagId) && it.toString().contains("\"remaining\"") }
        assertTrue(bean.toString().contains("\"remaining\":${remaining(rebuilt)}"), "its bag carries the debit: $bean")
    }

    /** #1033 D: Replace during an unfinished recipe run is refused before any
     * write; it would wipe the shots the run owns. */
    @Test fun `Replace is refused while a recipe run is open`() {
        val vm = setup()
        finish(vm, 1_000uL, 12_000uL, ShotDisposition.Record)
        assertTrue(localState(vm).recipeRunOpen)
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        val rows = VmHarness.rows(vm).map { it.id }
        VmHarness.onMain("the Replace") { vm.restoreBackupBytes(backup, MainViewModel.RestoreMode.WIPE) }
        VmHarness.idleUntil("the refusal") { vm.ui.value.userMessages.any { it.startsWith("Finish the recipe first") } }
        assertEquals(rows, VmHarness.rows(vm).map { it.id })
        // A run opened after the plan: the wipe itself refuses, never a
        // delete deferred behind a reported success.
        val history = VmHarness.library(vm).historyStoreForTest
        val owned = assertNotNull(history.openRecipeRunShots())
        assertTrue(owned.isNotEmpty())
        assertFails { kotlinx.coroutines.runBlocking { history.restoreRemove(owned.toList(), emptySet(), null) } }
        assertEquals(rows, VmHarness.rows(vm).map { it.id })
        assertTrue(owned.all { history.truthRowJsonForTest(it) != null })
    }

    /** A claimless pull, completed through the controller. */
    private fun unowned(vm: MainViewModel, at: ULong, frame: Byte) {
        val out = pull(vm, at, 12_000uL, frame)
        VmHarness.library(vm).captureCompletedShot(12_000L, 0f, null, null, now = 100_000L + (at + 12_000uL).toLong(),
            shotId = "shot:caller-id", disposition = ShotDisposition.Record, sampleCount = 1u, recipeCapture = assertNotNull(captureOf(out)))
    }

    /** A Replace whose final cleanup meets a shot entering the inbox: the
     * restore's deletes stay owed in its marker, the store lock goes, the
     * capture is delivered, and only then do the deletes run (#1047 review 2).
     * With [kill], the delivery fails and the app dies there: the next start
     * delivers the capture first, then the deletes. */
    private fun replaceMeetsACapture(kill: Boolean) {
        val vm = setup(arm = false)
        val controller = VmHarness.library(vm)
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        unowned(vm, 1_000uL, 3)
        waitWork(controller)
        val gone = VmHarness.rows(vm).single().id
        val inbox = File(VmHarness.app().filesDir, RecipeCaptureInbox.DIR_NAME)
        var owedSeen = false
        controller.beforeRestoreDeletesForTest = {
            controller.beforeRestoreDeletesForTest = null
            if (kill) SafeFile.beforeRename = { if (recording(it)) throw IOException("synthetic journal rename failure") }
            unowned(vm, 20_000uL, 6)
            // Intake needs no lock; the delivery waits for the restore's.
            while (!RecipeCaptureInbox.pending(inbox)) kotlinx.coroutines.delay(5)
            owedSeen = true
        }
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        val history = controller.historyStoreForTest
        assertTrue(owedSeen, "the cleanup met the capture")
        if (kill) {
            waitWork(controller)
            assertEquals(listOf("unowned"), controller.recipeInboxKindsForTest, "the capture waits in the inbox")
            assertTrue(vm.restoreEngine.owesDeletes(), "the deletes wait in the marker")
            VmHarness.end(viewModels)
            SafeFile.beforeRename = {}
            val rebuilt = VmHarness.build(viewModels)
            VmHarness.awaitStartupLoaded(rebuilt)
            VmHarness.idleUntil("the owed deletes") { rebuilt.restoreDeletesOwed?.isCompleted == true }
            assertFalse(rebuilt.restoreEngine.owesDeletes())
            val fresh = VmHarness.library(rebuilt)
            assertTrue(fresh.recipeInboxKindsForTest.isEmpty())
            assertNull(fresh.historyStoreForTest.truthRowJsonForTest(gone), "wiped by the Replace")
            assertEquals(1, VmHarness.rows(rebuilt).size, "the capture delivered")
        } else {
            VmHarness.idleUntil("the owed deletes") { vm.restoreDeletesOwed?.isCompleted == true }
            waitWork(controller)
            assertFalse(vm.restoreEngine.owesDeletes())
            assertTrue(controller.recipeInboxKindsForTest.isEmpty())
            assertNull(history.truthRowJsonForTest(gone), "wiped by the Replace")
            assertEquals(1, VmHarness.rows(vm).size, "the capture delivered")
        }
    }

    @Test fun `a shot entering the inbox during a Replace's final cleanup is delivered before its deletes`() =
        replaceMeetsACapture(kill = false)

    @Test fun `a shot entering the inbox during a Replace's final cleanup survives a kill there`() =
        replaceMeetsACapture(kill = true)

    /** #1033 D: Erase ends an open route and drops every completion it stored. */
    @Test fun `erase ends the route and empties the inbox`() {
        val vm = setup()
        val controller = VmHarness.library(vm)
        val core = VmHarness.bridge(vm)
        val seen = pull(vm, 1_000uL, 12_000uL, frame = 3)
        controller.captureCompletedShot(12_000L, 0f, null, null, now = 113_000L, shotId = "shot:caller-id",
            disposition = ShotDisposition.Record, sampleCount = 1u, recipeCapture = assertNotNull(captureOf(seen)))
        assertTrue(core.recipeAttributedActive())
        // Erase is refused while a cut holds the library: let the delivery land.
        waitWork(controller)
        vm.eraseAll()
        VmHarness.idleUntil("the erase") { !core.recipeAttributedActive() && controller.recipeInboxKindsForTest.isEmpty() }
        assertNull(core.recipePendingKind())
    }
}
