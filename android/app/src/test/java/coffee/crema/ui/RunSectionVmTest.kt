package coffee.crema.ui

import org.robolectric.annotation.GraphicsMode
import androidx.compose.ui.unit.dp
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.SemanticsActions
import android.app.Application
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertAny
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onChildren
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.BrewSeries
import coffee.crema.core.NotificationSource
import coffee.crema.core.StageMark
import coffee.crema.history.HistoryIndexReads
import coffee.crema.history.IndexWindow
import coffee.crema.history.Stage2Rule
import coffee.crema.history.StoredShot
import coffee.crema.persist.SafeFile
import coffee.crema.ui.recipes.RunRows
import coffee.crema.ui.recipes.RunSection
import coffee.crema.ui.recipes.RunSectionActions
import coffee.crema.ui.recipes.RunSectionCard
import coffee.crema.ui.recipes.linesKept
import coffee.crema.ui.recipes.tagWidths
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * History's Recipe section (recipes-unified §4.6, #1218) over the real core
 * and store, on both History screens: what each step asked and did, and that
 * Make again only picks. Invented recipes only.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RunSectionVmTest {
    @get:Rule(order = 0) val stage2 = Stage2Rule(enabled = true)
    // v2: what a screen reads off the main thread comes back on it, as on a
    // device. The first rule goes on right there on the IO thread and can lay
    // the screen out while the test does ("performMeasureAndLayout called
    // during measure layout").
    @get:Rule(order = 1) val compose = createComposeRule()
    private val viewModels = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() {
        AppBoot.enabledForTest = null
        VmHarness.end(viewModels)
    }

    private val id = "recipe:example"
    private fun shotStep(step: String) =
        """{"id":"$step","kind":"shot","profile":{"type":"profile","id":"p-1","name":"Example profile"},"yieldTarget":{"mode":"grams","value":36}}"""
    private val doc = """{"v":1,"id":"$id","name":"Flat white","createdAt":1,"updatedAt":1,"steps":[
        ${shotStep("s_shot0001")},${shotStep("s_shot0002")},{"id":"s_steam001","kind":"steam","milkG":130}]}"""
    private val run = """{"id":"run:1","recipeId":"$id","recipeName":"Flat white","recipe":$doc,"startedAt":1000,"endedAt":191000,"updatedAt":191000,"status":"complete","parts":[
        {"kind":"shot","stepId":"s_shot0001","status":"done","shotId":"shot-1"},{"kind":"shot","stepId":"s_shot0002","status":"done","shotId":"shot-2"},
        {"kind":"steam","stepId":"s_steam001","status":"done","weighedG":152,"ranS":33}]}"""

    private fun shot(n: Int) = StoredShot(
        id = "shot-$n", completedAtMs = 1_700_000_000_000 + n * 600_000, durationMs = 29_400, profileId = "p-1", profileName = "Example profile",
        doseG = 18.1f, doseSource = "scale", yieldG = 36.4f, yieldTargetG = 36f,
        run = Json.parseToJsonElement("""{"runId":"run:1","stepId":"s_shot000$n","stepNo":$n,"stepCount":3}"""),
    )

    /** A brew from before recipes: a name and stage marks, no run. */
    private val old = StoredShot(
        id = "shot-old", completedAtMs = 1_600_000_000_000, durationMs = 180_000, profileId = null, profileName = null,
        brewMethod = "v60", recipeName = "Flat white",
        brewSeries = BrewSeries(samples = emptyList(), stageMarks = listOf(StageMark(stepIndex = 0, elapsedMs = 0, targetWaterG = 50f), StageMark(stepIndex = 1, elapsedMs = 45_000))),
    )

    private fun session(): MainViewModel {
        VmHarness.boot = AppBootKind.Recipes
        val vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the boot") { VmHarness.library(vm).recipeRouteReadyNow }
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        val history = VmHarness.library(vm).historyStoreForTest
        runBlocking {
            assertTrue(history.restoreRuns(listOf(run)), "the run")
            assertTrue(history.save(listOf(shot(1), shot(2), old)), "its shots")
        }
        VmHarness.idleUntil("the rows") { vm.ui.value.history["shot-1"] != null && vm.ui.value.history["shot-old"] != null }
        return vm
    }

    private fun section(vm: MainViewModel, row: String): RunSection? =
        runBlocking { vm.runSection(VmHarness.library(vm).findShot(row)!!) }
    private fun lines(s: RunSection) = s.view.parts.map { p -> "${p.title}: " + p.value.joinToString("") { it.text } }

    @Test fun `each step shows what it asked and did`() {
        val s = assertNotNull(section(session(), "shot-1"))
        assertEquals("Example profile · 18.1 g weighed → 36.4 g (asked 36 g) · 29 s", lines(s)[0].removePrefix("Shot: "))
        assertEquals("Steam: 152 g weighed (asked 130 g) · ran 33 s", lines(s)[2])
        assertEquals(listOf("shot-1", "shot-2", null), s.view.parts.map { it.shotId })
        assertEquals(listOf("3 min 10 s"), s.view.facts)
        assertEquals(id, s.view.makeAgain)
        assertFalse(s.view.deleted)
    }

    @Test fun `a shot that is gone leaves out only its own numbers`() {
        val vm = session()
        VmHarness.onMain("delete") { vm.deleteShot("shot-2", alsoOnVisualizer = false) }
        VmHarness.idleUntil("it is gone") { VmHarness.library(vm).findShot("shot-2") == null }
        val s = assertNotNull(section(vm, "shot-1"))
        assertNull(s.view.parts[1].shotId)
        assertTrue("36.4 g" in lines(s)[0])
    }

    @Test fun `a deleted recipe says so and Make again is gone`() {
        val vm = session()
        VmHarness.onMain("delete") { vm.deleteBrewRecipe(id) }
        val v = assertNotNull(section(vm, "shot-1")).view
        assertTrue(v.deleted)
        assertNotNull(v.deletedAt)
        assertNull(v.makeAgain)
        assertEquals("Shot → 36 g, then Shot → 36 g, then Steam 130 g milk", v.madeAs)
    }

    @Test fun `a run of a built-in is named, isn't called deleted, and can be made again`() {
        val vm = session()
        val builtin = vm.ui.value.builtinRecipes.first()
        val ofBuiltin = run.replace(""""recipeId":"$id"""", """"recipeId":"${builtin.id}"""")
            .replace(""""recipeName":"Flat white"""", """"recipeName":"${builtin.name}"""").replace("run:1", "run:2")
        val row = shot(1).copy(id = "shot-b", run = Json.parseToJsonElement("""{"runId":"run:2","stepId":"s_shot0001","stepNo":1,"stepCount":3}"""))
        runBlocking {
            val history = VmHarness.library(vm).historyStoreForTest
            assertTrue(history.restoreRuns(listOf(ofBuiltin)))
            assertTrue(history.save(listOf(shot(1), shot(2), row)))
        }
        VmHarness.idleUntil("the row") { VmHarness.library(vm).findShot("shot-b") != null }
        val s = assertNotNull(section(vm, "shot-b"))
        assertFalse(s.view.deleted)
        assertEquals(builtin.id, s.view.makeAgain)
        compose.setContent { coffee.crema.ui.theme.CremaTheme { RunSectionCard(s, RunSectionActions({ null }, {}, {}, null, {}, {}, {}, {}), phone = true) } }
        compose.onNodeWithTag("run-recipe-name").onChildren().assertAny(hasText(builtin.name))
        assertTrue(VmHarness.onMain("make again") { vm.makeAgain(builtin.id) })
        assertEquals(builtin.id, vm.ui.value.activeRecipeId)
    }

    @Test fun `a brew from before recipes shows its stage marks`() {
        val s = assertNotNull(section(session(), "shot-old"))
        assertEquals(listOf("Step 1", "Step 2"), s.view.parts.map { it.title })
        assertEquals(id, s.view.makeAgain, "one recipe has its name")
        assertNull(s.recipeId)
    }

    @Test fun `Make again picks the recipe and arms nothing`() {
        val vm = session()
        assertTrue(VmHarness.onMain("ask") { vm.mayMakeAgain(id) })
        assertNull(vm.ui.value.activeRecipeId, "asking picks nothing")
        assertTrue(VmHarness.onMain("make again") { vm.makeAgain(id) })
        assertEquals(id, vm.ui.value.activeRecipeId)
        assertNull(VmHarness.ownState(vm).recipeRun.view, "no run until Start")
    }

    @Test fun `Make again is refused during a shot, and says what to finish`() {
        val vm = session()
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL)
        val before = vm.ui.value.userMessages.size
        assertFalse(VmHarness.onMain("make again") { vm.makeAgain(id) })
        assertNull(vm.ui.value.activeRecipeId)
        assertEquals("Finish the current shot first", vm.ui.value.userMessages.drop(before).single())
    }

    private fun walk(phone: Boolean) {
        val vm = session()
        val nav = mutableListOf<String>()
        VmHarness.onMain("open it") { vm.openShotInHistory("shot-1") }
        compose.setContent {
            coffee.crema.ui.theme.CremaTheme {
                if (phone) coffee.crema.ui.phone.PhoneHistoryScreen(vm, { nav += it }, {}) else coffee.crema.ui.screens.HistoryScreen(vm, { nav += it }, {})
            }
        }
        compose.waitUntil(10_000) { VmHarness.idle(); compose.onAllNodesWithTag("run-update").fetchSemanticsNodes().isNotEmpty() }
        compose.onAllNodesWithTag("run-part").assertCountEquals(2)
        compose.onNode(hasText("this shot") and hasText("1")).assertExists()
        compose.onNodeWithTag("run-open-shot").performScrollTo().performClick()
        compose.waitUntil(10_000) {
            VmHarness.idle()
            // "this shot" moved to the second step.
            compose.onAllNodes(hasText("this shot") and hasText("2")).fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNodeWithTag("run-make-again").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals(id, vm.ui.value.activeRecipeId)
        assertEquals(listOf("brew"), nav)
    }

    private val oneShot = """{"id":"run:3","recipeId":"$id","recipeName":"Flat white","recipe":$doc,"startedAt":1000,"endedAt":191000,"updatedAt":191000,"status":"complete","parts":[
        {"kind":"shot","stepId":"s_shot0001","status":"done","shotId":"shot-9"},{"kind":"steam","stepId":"s_steam001","status":"done","weighedG":152,"ranS":33}]}"""
    private val link = Json.parseToJsonElement("""{"runId":"run:3","stepId":"s_shot0001","stepNo":1,"stepCount":2}""")

    /** A run of one shot and its steam. */
    private fun oneShotSession(): MainViewModel = session().also { vm ->
        val history = VmHarness.library(vm).historyStoreForTest
        runBlocking {
            assertTrue(history.restoreRuns(listOf(oneShot)))
            assertTrue(history.save(listOf(shot(9).copy(run = link, recipeName = "Flat white", notes = "Sweet", rating = 4))))
        }
        VmHarness.idleUntil("the row") { vm.ui.value.history["shot-9"] != null }
    }
    private fun said(vm: MainViewModel, row: String) = section(vm, row)!!.view.parts.firstOrNull { it.shotId == row }?.takeOut
    private fun own(vm: MainViewModel) = VmHarness.library(vm).historyStoreForTest.rows().filter { it.runOnly }
    private fun takeOut(vm: MainViewModel, row: String): UndoNotice {
        val before = vm.runTakeOut.undo.value?.seq
        VmHarness.onMain("take out") { vm.runTakeOut.start(VmHarness.library(vm).findShot(row)!!, said(vm, row)!!) }
        VmHarness.idleUntil("it is out") { vm.runTakeOut.undo.value.let { it != null && it.seq != before } }
        return vm.runTakeOut.undo.value!!
    }

    @Test fun `a shot leaves its recipe, the steam keeps a row, and Undo puts both back`() {
        val vm = oneShotSession()
        val notice = takeOut(vm, "shot-9")
        assertEquals("Removed from Flat white · the steam stays in the run", notice.message)
        val out = VmHarness.library(vm).findShot("shot-9")!!
        assertEquals(listOf(null, null, "Sweet", 4), listOf(out.run, out.recipeName, out.notes, out.rating))
        assertNull(section(vm, "shot-9"))
        val left = own(vm).single()
        assertEquals("A recipe run · no shot", rows(vm, left.id).getValue(left.id).note)

        // Edited while it is out.
        VmHarness.onMain("note") { vm.setShotNextPlan("shot-9", "Finer") }
        VmHarness.onMain("undo") { vm.runTakeOut.undo(notice.seq) }
        VmHarness.idleUntil("it is back") { VmHarness.library(vm).findShot("shot-9")?.run != null }
        val back = VmHarness.library(vm).findShot("shot-9")!!
        assertEquals(listOf(link, "Flat white", "Sweet", "Finer"), listOf(back.run, back.recipeName, back.notes, back.nextPlan))
        assertTrue(own(vm).isEmpty(), "the steam's own row goes again")
        assertNotNull(said(vm, "shot-9"))
        assertNull(vm.runTakeOut.undo.value)
        // What memory says is what the file holds.
        val stored = runBlocking { VmHarness.library(vm).historyStoreForTest.loadAll() }.view.first { it.id == "shot-9" }
        assertEquals(listOf(link, "Finer"), listOf(stored.run, stored.nextPlan))
    }

    @Test fun `an Undo the history refuses says why and changes nothing`() {
        val vm = oneShotSession()
        val notice = takeOut(vm, "shot-9")
        // The job ends once the delete is on disk.
        val deleted = assertNotNull(VmHarness.onMain("delete") { vm.deleteShot("shot-9", alsoOnVisualizer = false) })
        VmHarness.idleUntil("it is gone") { deleted.isCompleted }
        val before = vm.ui.value.userMessages.size
        VmHarness.onMain("undo") { vm.runTakeOut.undo(notice.seq) }
        VmHarness.idleUntil("it says so") { vm.ui.value.userMessages.size > before }
        assertTrue(vm.ui.value.userMessages.last().startsWith("Couldn’t put the shot back in its recipe"))
        assertEquals(1, own(vm).size)
    }

    @Test fun `a take-out that can't be written now offers Try again`() {
        val vm = oneShotSession()
        val line = said(vm, "shot-9")!!
        val history = VmHarness.library(vm).historyStoreForTest
        val heads = history.recipeHeadPending
        history.recipeHeadPending = { true }
        VmHarness.onMain("take out") { vm.runTakeOut.start(VmHarness.library(vm).findShot("shot-9")!!, line) }
        VmHarness.idleUntil("it failed") { vm.runTakeOut.failed.value != null }
        val notice = vm.runTakeOut.failed.value!!
        assertEquals("Couldn’t take the shot out of its recipe.", notice.message)
        assertEquals(link, VmHarness.library(vm).findShot("shot-9")!!.run)
        assertNull(vm.runTakeOut.undo.value)
        history.recipeHeadPending = heads
        VmHarness.onMain("try again") { vm.runTakeOut.tryAgain(notice.seq) }
        VmHarness.idleUntil("it is out") { vm.runTakeOut.undo.value != null }
        assertNull(vm.runTakeOut.failed.value)
        assertNull(VmHarness.library(vm).findShot("shot-9")!!.run)
    }

    @Test fun `a restored run that owns its shot again shows so at once`() {
        val vm = oneShotSession()
        takeOut(vm, "shot-9")
        assertTrue(runBlocking { VmHarness.library(vm).historyStoreForTest.restoreRuns(listOf(oneShot.replace("\"updatedAt\":191000", "\"updatedAt\":9999999999999"))) })
        assertEquals(link, VmHarness.library(vm).findShot("shot-9")!!.run)
        assertTrue(own(vm).isEmpty())
    }

    /** #1255 review: the run merge takes the run's own row here away, as the shot is linked again. */
    @Test fun `a Replace brings back the note the backup has on a run's own row`() = ownRowNote(MainViewModel.RestoreMode.WIPE)

    /** #1262: in Merge too, the row the run merge takes away here comes back as the backup's. */
    @Test fun `a Merge brings back the note the backup has on a run's own row`() = ownRowNote(MainViewModel.RestoreMode.MERGE)

    private fun ownRowNote(mode: MainViewModel.RestoreMode) {
        val vm = oneShotSession()
        val history = VmHarness.library(vm).historyStoreForTest
        // As history.db holds it, in the core's row shape or this app's.
        fun note(id: String) = assertNotNull(history.truthRowJsonForTest(id), "the row is there")
            .let { Json.parseToJsonElement(it).jsonObject }.let { it["metadata"]?.jsonObject ?: it }["notes"]?.jsonPrimitive?.content
        fun write(id: String, text: String) {
            VmHarness.onMain("note") { VmHarness.library(vm).updateShot(id, 0, text) }
            VmHarness.idleUntil("the note") { VmHarness.library(vm).findShot(id)!!.notes.orEmpty() == text }
        }
        val first = takeOut(vm, "shot-9")
        val left = own(vm).single().id
        // The backup: the shot put back, and a note on the steam's own row.
        write(left, "Silky")
        VmHarness.onMain("undo") { vm.runTakeOut.undo(first.seq) }
        VmHarness.idleUntil("it is back") { VmHarness.library(vm).findShot("shot-9")?.run != null }
        assertEquals("Silky", note(left))
        val backup = newerRun(assertNotNull(VmHarness.backupBytes(vm)))
        // Here: the shot out, and no note.
        write(left, "")
        takeOut(vm, "shot-9")
        assertEquals(left, own(vm).single().id)

        VmHarness.restore(vm, backup, mode)
        assertEquals(link, VmHarness.library(vm).findShot("shot-9")!!.run, "the backup's run won")
        assertEquals("Silky", note(left))
        assertEquals("Silky", own(vm).single().notes)
    }

    /** The backup's run:3 written after this device's. */
    private fun newerRun(zip: ByteArray): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        java.util.zip.ZipInputStream(zip.inputStream()).use { from ->
            java.util.zip.ZipOutputStream(out).use { to ->
                while (true) {
                    val e = from.nextEntry ?: break
                    val bytes = from.readBytes()
                    to.putNextEntry(java.util.zip.ZipEntry(e.name))
                    to.write(
                        if (!e.name.endsWith(".jsonl")) bytes else bytes.decodeToString().lines().joinToString("\n") { l ->
                            // A record may be kept as text inside the line.
                            if ("run:3" in l && "detached" !in l && "parts" in l) l.replace(Regex("""(updatedAt\\*":)\d{6,}""")) { it.groupValues[1] + "9999999999999" } else l
                        }.toByteArray().also { if (e.name.endsWith(".jsonl")) assertTrue("9999999999999" in it.decodeToString(), "the run is newer") },
                    )
                }
            }
        }
        return out.toByteArray()
    }

    private fun takeOutOnScreen(phone: Boolean) {
        val vm = oneShotSession()
        VmHarness.onMain("open it") { vm.openShotInHistory("shot-9") }
        compose.setContent {
            coffee.crema.ui.theme.CremaTheme {
                if (phone) coffee.crema.ui.phone.PhoneHistoryScreen(vm, {}, {}) else coffee.crema.ui.screens.HistoryScreen(vm, {}, {})
            }
        }
        compose.waitUntil(10_000) { VmHarness.idle(); compose.onAllNodesWithTag("run-update").fetchSemanticsNodes().isNotEmpty() }
        if (!phone) {
            compose.onNode(hasText("Recipes") and androidx.compose.ui.test.hasClickAction()).performClick()
            VmHarness.onMain("open it") { vm.openShotInHistory("shot-9") }
            compose.waitUntil(10_000) { VmHarness.idle(); compose.onAllNodesWithTag("run-update").fetchSemanticsNodes().isNotEmpty() }
        }
        // Typed, not saved.
        VmHarness.onMain("type") { vm.editShot("shot-9", vm.shotEdits.generation) { it.copy(notes = "Typed") } }
        val clickable = androidx.compose.ui.test.hasClickAction()
        if (phone) {
            // The bar's ⋮: the rightmost button of the top row.
            val nodes = compose.onAllNodes(clickable)
            val bounds = nodes.fetchSemanticsNodes().map { it.boundsInRoot }
            val top = bounds.minOf { it.top }
            nodes[bounds.indices.filter { bounds[it].top < top + 40 }.maxBy { bounds[it].right }].performClick()
        } else {
            val buttons = compose.onAllNodes(clickable and androidx.compose.ui.test.hasAnyAncestor(androidx.compose.ui.test.hasTestTag("run-section")))
            buttons[buttons.fetchSemanticsNodes().lastIndex].performScrollTo().performClick()
        }
        compose.onNode(hasText("Not part of a recipe")).performClick()
        compose.waitUntil(10_000) { VmHarness.idle(); vm.runTakeOut.undo.value != null && compose.onAllNodesWithTag("run-section").fetchSemanticsNodes().isEmpty() }
        assertEquals("Typed", vm.shotEdits.draft?.notes, "the shot stays open with what was typed")
        VmHarness.onMain("undo") { vm.runTakeOut.undo(vm.runTakeOut.undo.value!!.seq) }
        compose.waitUntil(10_000) { VmHarness.idle(); compose.onAllNodesWithTag("run-section").fetchSemanticsNodes().isNotEmpty() }
        assertEquals("Typed", vm.shotEdits.draft?.notes)
    }

    private val tea = """{"id":"run:2","recipeId":"recipe:tea","recipeName":"Tea","recipe":{"v":1,"id":"recipe:tea","name":"Tea","createdAt":1,"updatedAt":1,"steps":[
        {"id":"s_steep001","kind":"steep","seconds":180}]},"startedAt":1000,"endedAt":221000,"updatedAt":221000,"status":"complete","parts":[]}"""

    private fun rows(vm: MainViewModel, vararg ids: String) =
        runBlocking { vm.runRows(ids.map { VmHarness.library(vm).findShot(it)!! }) }

    @Test fun `each row says which recipe made it, and the first shot what the milk did`() {
        val vm = session()
        val views = rows(vm, "shot-2", "shot-1", "shot-old")
        assertEquals(listOf("Flat white", "Flat white", "Flat white"), listOf("shot-1", "shot-2", "shot-old").map { views.getValue(it).name })
        assertEquals("+ milk 152 g · 33 s", views.getValue("shot-1").parts)
        assertNull(views.getValue("shot-2").parts)
        assertEquals(listOf("2 of 3"), views.getValue("shot-2").tags.map { it.text })
        assertEquals("guided, before recipes", views.getValue("shot-old").note)
        VmHarness.onMain("delete") { vm.deleteBrewRecipe(id) }
        assertEquals(listOf("1 of 3", "recipe deleted"), rows(vm, "shot-1").getValue("shot-1").tags.map { it.text })
    }

    @Test fun `a row asks in whole blocks around the screen`() {
        assertEquals(0 until 64, RunRows.range(0, 9, 500))
        assertEquals(0 until 96, RunRows.range(40, 51, 500))
        assertEquals(448 until 500, RunRows.range(481, 499, 500))
        assertTrue(RunRows.range(0, 0, 0).isEmpty())
    }

    @Test fun `tags give way only once the name has its characters`() {
        assertEquals(listOf(50, 60), tagWidths(listOf(50, 60), room = 120, least = 26))
        assertEquals(listOf(40, 48), tagWidths(listOf(50, 60), room = 88, least = 26))
        assertEquals(listOf(0, 0), tagWidths(listOf(50, 60), room = 30, least = 26))
        assertEquals(listOf(0), tagWidths(listOf(50), room = -10, least = 26))
    }

    /** A row is as tall before its run is read as after, with a steps' line or without. */
    private fun heights(phone: Boolean) {
        val vm = session()
        val views = rows(vm, "shot-1", "shot-2")
        val read = androidx.compose.runtime.mutableStateOf(false)
        compose.setContent {
            coffee.crema.ui.theme.CremaTheme {
                androidx.compose.foundation.layout.Column {
                    listOf("shot-1", "shot-2").forEach { row ->
                        val shot = VmHarness.library(vm).findShot(row)!!
                        val recipe = views.getValue(row).takeIf { read.value }
                        androidx.compose.foundation.layout.Box(androidx.compose.ui.Modifier.testTag(row)) {
                            if (phone) coffee.crema.ui.phone.PhoneShotRow(shot, recipe, linesKept(shot, true), syncing = false, weightUnit = "g", onOpen = {})
                            else coffee.crema.ui.screens.ShotRow(shot, recipe, linesKept(shot, true), selected = false, syncing = false, weightUnit = "g", onClick = {})
                        }
                    }
                }
            }
        }
        fun tall() = listOf("shot-1", "shot-2").map { compose.onNodeWithTag(it).fetchSemanticsNode().size.height }
        val before = tall()
        assertEquals(before[0], before[1])
        read.value = true
        compose.waitForIdle()
        compose.onAllNodesWithTag("run-row-parts", useUnmergedTree = true).assertCountEquals(1)
        assertEquals(before, tall())
    }

    @Test @Config(qualifiers = "w411dp-h891dp-xhdpi") fun `a phone row keeps its height when its run is read`() = heights(true)
    @Test @Config(qualifiers = "w1280dp-h800dp-land-mdpi") fun `a tablet row keeps its height when its run is read`() = heights(false)

    private fun list(phone: Boolean, vm: MainViewModel = session()) {
        runBlocking {
            val history = VmHarness.library(vm).historyStoreForTest
            assertTrue(history.restoreRuns(listOf(tea)))
            assertTrue(history.save(listOf(StoredShot(id = "shot-tea", completedAtMs = 1_700_003_000_000, durationMs = 0, profileId = null, profileName = null, recipeName = "Tea", runOnly = true, drinker = "Sam", run = Json.parseToJsonElement("""{"runId":"run:2","stepCount":1}""")))))
        }
        VmHarness.idleUntil("the tea") { vm.ui.value.history["shot-tea"] != null }
        compose.setContent {
            // Its own list memory: another test's open shot stays there.
            androidx.compose.runtime.CompositionLocalProvider(LocalListMemory provides remember { ListMemory() }) {
                coffee.crema.ui.theme.CremaTheme {
                    if (phone) coffee.crema.ui.phone.PhoneHistoryScreen(vm, {}, {}) else coffee.crema.ui.screens.HistoryScreen(vm, {}, {})
                }
            }
        }
        // Each row's run is read on its own: wait for both rows' words, not for the first line that shows (#1384).
        val read = listOf(hasText("+ milk 152 g · 33 s"), hasText("Tea · Sam") and hasText("3 min 40 s"))
        compose.waitUntil(10_000) { VmHarness.idle(); read.all { compose.onAllNodes(it).fetchSemanticsNodes().isNotEmpty() } }
        compose.onAllNodes(hasText("+ milk 152 g · 33 s")).assertAny(hasText("Example profile", substring = true))
        compose.onAllNodes(hasText("Tea · Sam") and hasText("A recipe run · no shot")).assertCountEquals(1)
        compose.onAllNodes(hasText("Tea · Sam") and hasText("3 min 40 s")).assertCountEquals(1)
        compose.onAllNodes(hasText("Tea · Sam") and hasText("—")).assertCountEquals(0)
    }

    @Test @Config(qualifiers = "w411dp-h1600dp-xhdpi") fun `a phone's rows show the recipe`() = list(true)
    @Test @Config(qualifiers = "w1280dp-h800dp-land-mdpi") fun `a tablet's rows show the recipe`() = list(false)

    /** History opened just after the start draws from memory until the index is ready: its rows stay as it takes over. */
    private fun indexTakesOver(phone: Boolean) {
        val vm = session()
        VmHarness.idleUntil("the index") { vm.historyIndexReads.value != null }
        val reads = VmHarness.indexReads(vm)
        val index = reads.value!!
        reads.value = null
        list(phone, vm)
        compose.mainClock.autoAdvance = false
        IndexWindow.lastFirstPageMs = null
        reads.value = HistoryIndexReads(index.bridge, index.notices, index.decode)
        val names = hasTestTag("run-row-name") or hasTestTag("row-name")
        var after = 0
        // Each frame until the index has its first page, and some after it.
        VmHarness.idleUntil("the index's page") {
            compose.mainClock.advanceTimeByFrame()
            assertEquals(4, compose.onAllNodes(names, useUnmergedTree = true).fetchSemanticsNodes().size, "every row stays")
            if (IndexWindow.lastFirstPageMs != null) after++
            after > 20
        }
        // It did take over: the rows drawn follow it.
        compose.mainClock.autoAdvance = true
        runBlocking { assertTrue(VmHarness.library(vm).historyStoreForTest.save(listOf(shot(9)))) }
        compose.waitUntil(10_000) { VmHarness.idle(); compose.onAllNodes(names, useUnmergedTree = true).fetchSemanticsNodes().size == 5 }
    }

    @Test @Config(qualifiers = "w411dp-h1600dp-xhdpi") fun `a phone's rows stay as the index takes over`() = indexTakesOver(true)
    @Test @Config(qualifiers = "w1280dp-h800dp-land-mdpi") fun `a tablet's rows stay as the index takes over`() = indexTakesOver(false)

    /** #1238: on a small tablet each row goes on two lines, as web's do; at 1280 dp on one. No name is cut short. */
    private fun stacking(stacked: Boolean) {
        list(false)
        val named = hasTestTag("run-row-name") or hasTestTag("row-name")
        // The four rows, each with its run read: both screens show them all.
        compose.waitUntil(10_000) { VmHarness.idle(); compose.onAllNodes(named, useUnmergedTree = true).fetchSemanticsNodes().size == 4 }
        compose.waitForIdle()
        val names = compose.onAllNodes(named, useUnmergedTree = true).fetchSemanticsNodes()
        val stars = compose.onAllNodesWithTag("row-stars", useUnmergedTree = true).fetchSemanticsNodes()
        assertEquals(4, stars.size)
        for (name in names) {
            val text = name.config[SemanticsProperties.Text].joinToString()
            val layout = mutableListOf<TextLayoutResult>()
            name.config[SemanticsActions.GetTextLayoutResult].action?.invoke(layout)
            assertFalse(layout.single().hasVisualOverflow, "“$text” is cut short")
            // Its own row's stars: the nearest at or below the name's top (the row above's are above it).
            val star = stars.filter { it.boundsInRoot.center.y >= name.boundsInRoot.top }.minBy { it.boundsInRoot.center.y - name.boundsInRoot.center.y }
            // Stacked, the stars start under the name; on one line, after it.
            assertEquals(stacked, star.boundsInRoot.left < name.boundsInRoot.right, "the stars of “$text” under its name")
        }
    }

    // Real text measurement: legacy graphics measures text unlike a device.
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Test @Config(qualifiers = "w1024dp-h768dp-land-mdpi") fun `on a small tablet each row goes on two lines`() = stacking(true)
    // Real text measurement: legacy graphics measures text unlike a device.
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Test @Config(qualifiers = "w1280dp-h800dp-land-mdpi") fun `on a large tablet each row stays on one line`() = stacking(false)

    @Test fun `rows stack below web's width, sooner with larger text`() {
        assertTrue(coffee.crema.ui.screens.rowsStacked(320.dp, 1f))
        assertFalse(coffee.crema.ui.screens.rowsStacked(480.dp, 1f))
        assertTrue(coffee.crema.ui.screens.rowsStacked(480.dp, 1.15f))
    }

    @Test @Config(qualifiers = "w411dp-h891dp-xhdpi") fun `on a phone the section opens the run's other shot and makes it again`() = walk(true)
    @Test @Config(qualifiers = "w1280dp-h800dp-land-mdpi") fun `on a tablet the section opens the run's other shot and makes it again`() = walk(false)

    @Test @Config(qualifiers = "w411dp-h891dp-xhdpi") fun `on a phone the menu takes the shot out and Undo puts it back`() = takeOutOnScreen(true)
    @Test @Config(qualifiers = "w1280dp-h800dp-land-mdpi") fun `on a tablet the menu takes the shot out and Undo puts it back`() = takeOutOnScreen(false)
}
