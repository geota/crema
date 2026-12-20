package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.lifecycle.ViewModelStore
import coffee.crema.history.Stage2Rule
import coffee.crema.history.StoredShot
import coffee.crema.persist.SafeFile
import coffee.crema.ui.recipes.UpdateRecipeSheet
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * "Update … from this" (recipes-unified §4.6, #863) over the real core and
 * store: the sheet's rows and ticks, that only Update recipe writes, once,
 * with one Undo, and that a missing shot row or a deleted recipe is safe.
 * Invented recipes only.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeUpdateVmTest {
    @get:Rule(order = 0) val stage2 = Stage2Rule(enabled = true)
    @get:Rule(order = 1) val compose = createComposeRule()
    private val viewModels = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() {
        AppBoot.enabledForTest = null
        VmHarness.end(viewModels)
    }

    private val id = "recipe:example"
    private val doc = """{"v":1,"id":"$id","name":"Flat white","createdAt":1,"updatedAt":1,"steps":[
        {"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"p-1","name":"Example profile"},"yieldTarget":{"mode":"grams","value":36}},
        {"id":"s_steam001","kind":"steam","milkG":130}]}"""
    private fun run(shot: String = "shot-1", recipe: String = id) =
        """{"id":"run:1","recipeId":"$recipe","recipeName":"Flat white","recipe":$doc,"startedAt":10,"endedAt":20,"updatedAt":20,"status":"complete","parts":[
        {"kind":"shot","stepId":"s_shot0001","status":"done","shotId":"$shot"},{"kind":"steam","stepId":"s_steam001","status":"done","weighedG":150}]}"""

    /** A session with the recipe, its run and the run's shot: the cup was set to 40 g. */
    private fun session(runJson: String = run()): MainViewModel {
        VmHarness.boot = AppBootKind.Recipes
        val vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the boot") { VmHarness.library(vm).recipeRouteReadyNow }
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        val shot = StoredShot(
            id = "shot-1", completedAtMs = 1_700_000_000_100, durationMs = 30_000, profileId = "p-1", profileName = "Example profile",
            doseG = 18.1f, doseSource = "scale", yieldG = 40.4f, yieldTargetG = 40f,
            run = Json.parseToJsonElement("""{"runId":"run:1","stepId":"s_shot0001","stepNo":1,"stepCount":2}"""),
        )
        val history = VmHarness.library(vm).historyStoreForTest
        runBlocking {
            assertTrue(history.restoreRuns(listOf(runJson)), "the run")
            assertTrue(history.save(listOf(shot)), "its shot")
        }
        VmHarness.idleUntil("the row") { VmHarness.library(vm).findShot("shot-1") != null }
        return vm
    }

    private fun open(vm: MainViewModel) {
        VmHarness.onMain("open") { vm.startRecipeUpdate("shot-1") }
        VmHarness.idleUntil("the sheet") { vm.recipeUpdates.sheet.value != null }
    }

    private fun stored(vm: MainViewModel): JsonObject = Json.parseToJsonElement(assertNotNull(vm.recipeDocJson(id))).jsonObject
    private fun step(vm: MainViewModel, i: Int) = stored(vm).getValue("steps").jsonArray[i].jsonObject
    private fun rows(vm: MainViewModel) = vm.recipeUpdates.sheet.value!!.diff.rows.map { listOf(it.label, it.from, it.to, it.defaultTicked) }
    private fun yieldOf(vm: MainViewModel) = step(vm, 0)["yieldTarget"]!!.jsonObject["value"].toString().toFloat()

    @Test fun `the sheet writes only what is ticked, once, and Undo puts it all back`() {
        val vm = session()
        assertEquals("Flat white", runBlocking { vm.updatableRecipe(VmHarness.library(vm).findShot("shot-1")!!) })
        val before = stored(vm)
        open(vm)
        assertEquals(
            listOf(listOf("Dose", "the profile’s", "18.1 g", false), listOf("Yield", "36 g", "40 g", true), listOf("Milk", "130 g", "150 g", false)),
            rows(vm),
        )
        compose.setContent { coffee.crema.ui.theme.CremaTheme { UpdateRecipeSheet(vm.recipeUpdates) } }
        val boxes = compose.onAllNodesWithTag("recipe-update-row")
        boxes[0].assertIsOff()
        boxes[1].assertIsOn()
        boxes[2].assertIsOff()
        assertEquals(before, stored(vm), "nothing is written by opening it")
        boxes[2].performClick()
        compose.onNodeWithTag("recipe-update-save").performClick()
        compose.waitForIdle()
        assertNull(vm.recipeUpdates.sheet.value)
        assertEquals(40f, yieldOf(vm))
        assertEquals("150.0", step(vm, 1)["milkG"].toString())
        val notice = assertNotNull(vm.recipeUpdates.undo.value)
        assertEquals("Flat white updated", notice.message)
        VmHarness.onMain("undo") { vm.recipeUpdates.undo(notice.seq) }
        assertEquals(36f, yieldOf(vm))
        assertEquals("130.0", step(vm, 1)["milkG"].toString())
        assertNull(vm.recipeUpdates.undo.value)
    }

    @Test fun `Cancel writes nothing`() {
        val vm = session()
        val before = stored(vm)
        open(vm)
        VmHarness.onMain("cancel") { vm.recipeUpdates.cancel() }
        assertNull(vm.recipeUpdates.sheet.value)
        assertEquals(before, stored(vm))
        assertNull(vm.recipeUpdates.undo.value)
    }

    @Test fun `a recipe edited while the sheet is open shows its new list first`() {
        val vm = session()
        open(vm)
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc.replace("\"value\":36", "\"value\":38")))
        VmHarness.onMain("confirm") { vm.recipeUpdates.confirm(listOf(false, true, false)) }
        assertEquals(38f, yieldOf(vm), "not written yet")
        assertEquals(listOf("Yield", "38 g", "40 g", false), rows(vm)[1])
    }

    @Test fun `Undo leaves a later edit alone`() {
        val vm = session()
        open(vm)
        VmHarness.onMain("confirm") { vm.recipeUpdates.confirm(listOf(false, true, false)) }
        assertEquals(40f, yieldOf(vm))
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc.replace("\"value\":36", "\"value\":42")))
        VmHarness.onMain("undo") { vm.recipeUpdates.undo(vm.recipeUpdates.undo.value!!.seq) }
        assertEquals(42f, yieldOf(vm))
    }

    @Test fun `a shot row that is gone leaves only its own rows out`() {
        val vm = session(run(shot = "shot-gone"))
        open(vm)
        assertEquals(listOf(listOf("Milk", "130 g", "150 g", false)), rows(vm))
        assertTrue(vm.recipeUpdates.sheet.value!!.shotGone)
    }

    @Test fun `a deleted recipe isn't offered, and isn't brought back`() {
        val vm = session()
        open(vm)
        VmHarness.onMain("delete") { vm.deleteBrewRecipe(id) }
        VmHarness.onMain("confirm") { vm.recipeUpdates.confirm(listOf(false, true, false)) }
        assertNull(vm.recipeDocJson(id))
        assertNull(runBlocking { vm.updatableRecipe(VmHarness.library(vm).findShot("shot-1")!!) })
    }
}
