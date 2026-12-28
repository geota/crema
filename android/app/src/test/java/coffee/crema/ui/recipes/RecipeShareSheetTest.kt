package coffee.crema.ui.recipes

import android.app.Application
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import androidx.compose.runtime.getValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.core.ContainerDraft
import coffee.crema.core.ContainerShape
import coffee.crema.core.newRecipeId
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.VmHarness
import coffee.crema.ui.theme.CremaTheme
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The share sheet (recipes-unified §7.3, designs/recipes/model.html screen 2)
 * over a real VM and the real core: the formats, what each file holds, and
 * Copy and Share. Invented recipes and containers only.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h900dp-land")
class RecipeShareSheetTest {
    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()
    private val app get() = VmHarness.app()

    @After
    fun tearDown() = VmHarness.end(store)

    private fun vm(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.appStart(vm)
        return vm
    }

    private fun show(vm: MainViewModel, doc: String) {
        vm.shareRecipe(assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc), "stored"))
        compose.setContent {
            val ui by vm.ui.collectAsStateWithLifecycle()
            CremaTheme { RecipeShareSheet(ui, vm, wide = true) }
        }
        compose.waitForIdle()
    }

    /** A shot on a built-in profile, then milk in a stored jug. */
    private fun flatWhite(vm: MainViewModel): String {
        vm.saveContainer(null, ContainerDraft("Example jug", 342f, null, ContainerShape.Jug))
        VmHarness.idleUntil("the jug") { vm.ui.value.containers.isNotEmpty() }
        val profile = vm.ui.value.profiles.first()
        return """{"v":1,"id":"${newRecipeId()}","name":"Example flat white","steps":[""" +
            """{"id":"s_shot0001","kind":"shot","doseG":18.0,"profile":{"type":"profile","id":"${profile.id}","name":"Example"}},""" +
            """{"id":"s_steam001","kind":"steam","steamS":28.0,"vesselId":"${vm.ui.value.containers.single().id}"}],"createdAt":1,"updatedAt":1}"""
    }

    private fun tap(tag: String) {
        compose.onNodeWithTag(tag).performClick()
        compose.waitForIdle()
    }

    @Test
    fun `the sheet lists what the picked file holds, copies it and hands it to the system`() {
        val vm = vm()
        show(vm, flatWhite(vm))
        compose.onNodeWithTag("recipe-share-file", useUnmergedTree = true).assertTextEquals("Example flat white.crema-recipe.json")
        assertEquals(
            listOf("Example flat white" to "2 steps", vm.ui.value.profiles.first().name to "built-in · by id", "Example jug · 342 g empty" to "container ref"),
            vm.recipeShare.value!!.sheet.formats.first().contents.map { it.title to it.detail },
        )
        compose.onAllNodesWithTag("recipe-share-item").fetchSemanticsNodes().let { assertEquals(3, it.size) }

        tap("recipe-share-format-decenza")
        compose.onNodeWithTag("recipe-share-file", useUnmergedTree = true).assertTextEquals("Example flat white.decenza.json")
        compose.onNodeWithText("Left out").assertIsDisplayed()
        compose.onNodeWithText("pitcher").assertIsDisplayed()
        tap("recipe-share-copy")
        val clip = (app.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).primaryClip!!.getItemAt(0).text.toString()
        assertEquals("decenza", RecipeShare.preview(::coreCall, clip, emptyList(), emptyList(), emptyList()).getOrThrow().format)
        compose.onNodeWithTag("recipe-share-copy").assertTextContains("Copied")
        // Another format isn't the one on the clipboard.
        tap("recipe-share-format-decaid")
        compose.onNodeWithTag("recipe-share-copy").assertTextContains("Copy")

        tap("recipe-share-send")
        val chooser = assertNotNull(shadowOf(app).nextStartedActivity ?: shadowOf(app).peekNextStartedActivity(), "the system sheet")
        assertEquals(Intent.ACTION_CHOOSER, chooser.action)
        assertNull(vm.recipeShare.value, "sharing closes the sheet")
    }

    @Test
    fun `a hand brew has only Crema's format, and the sheet says why`() {
        val vm = vm()
        show(
            vm,
            """{"v":1,"id":"${newRecipeId()}","name":"Example V60","brew":{"method":"v60","doseG":15.0,"water":{"mode":"grams","value":250.0}},""" +
                """"steps":[{"id":"s_pour0001","kind":"pour","target":{"mode":"total","g":250.0,"on":"cupScale"},"advance":"auto"}],"createdAt":1,"updatedAt":1}""",
        )
        for (format in listOf("decaid", "decenza")) compose.onNodeWithTag("recipe-share-format-$format").assertIsNotEnabled().assertTextContains("Machine recipes only")
        assertTrue(vm.recipeShare.value!!.sheet.note!!.startsWith("No other app"))
        vm.closeRecipeShare()
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-share").assertDoesNotExist()
    }

    /** A file the system's picker handed over, by name. */
    private fun picked(vm: MainViewModel, name: String, text: String) {
        val file = java.io.File(app.cacheDir, name).apply { writeText(text) }
        vm.previewRecipeImport(android.net.Uri.fromFile(file))
        VmHarness.idleUntil("the preview") { vm.recipeImport.value != null }
        compose.setContent { CremaTheme { RecipeImportSheet(vm, wide = true) } }
        compose.waitForIdle()
    }

    private val MainViewModel.importRows get() = recipeImport.value!!.rows.map { "${it.kind.string} ${it.what} | ${it.theirs} | ${it.ours}" }

    @Test
    fun `an import is matched against this library, and only Import writes it`() {
        val vm = vm()
        val stored = flatWhite(vm)
        val ui = vm.ui.value
        vm.shareRecipe(assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(stored), "stored"))
        val file = vm.recipeShare.value!!.sheet.formats.first().file!!
        vm.closeRecipeShare()

        picked(vm, "example.crema-recipe.json", file.text)
        compose.onNodeWithTag("recipe-import-file", useUnmergedTree = true).assertTextEquals("example.crema-recipe.json · Crema recipe")
        compose.onNodeWithTag("recipe-import-name", useUnmergedTree = true).assertTextEquals("Example flat white (2)")
        assertEquals(
            listOf(
                "warn Name | Example flat white | you have one: imports as “Example flat white (2)”",
                "ok Profile | ${ui.profiles.first().name} · built-in | yours, by id",
                "ok Container | Example jug · 342 g | your Example jug · 342 g",
            ),
            vm.importRows,
        )
        assertEquals(3, compose.onAllNodesWithTag("recipe-import-row").fetchSemanticsNodes().size)
        assertEquals(1, vm.ui.value.brewLibrary.ownDocRecipes.size, "nothing is written by looking")
        tap("recipe-import-apply")
        VmHarness.idleUntil("the import") { vm.ui.value.brewLibrary.ownDocRecipes.size == 2 }
        assertEquals(setOf("Example flat white", "Example flat white (2)"), vm.ui.value.brewLibrary.ownDocRecipes.map { it.name }.toSet())
    }

    /** decaid writes the profile out in full: one that ships with Crema isn't added again. */
    @Test
    fun `a built-in profile in another app's file is found by its content`() {
        val vm = vm()
        vm.shareRecipe(assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(flatWhite(vm)), "stored"))
        val text = vm.recipeShare.value!!.sheet.formats.first { it.format == "decaid" }.file!!.text
        val bare = Json.parseToJsonElement(text).jsonObject.toMutableMap().apply {
            // As decaid's own file: without what Crema put in to read it back.
            this["context"] = JsonObject(getValue("context").jsonObject - "extras")
        }
        vm.closeRecipeShare()
        picked(vm, "example.workflow.json", JsonObject(bare).toString())
        assertEquals("ok", vm.recipeImport.value!!.rows.first { it.what == "Profile" }.kind.string, vm.importRows.toString())
    }

    @Test
    fun `a profile the file only names is asked for, and Import waits`() {
        val vm = vm()
        picked(vm, "example.json", """{"id":1,"name":"Example","profileTitle":"Nobody has this"}""")
        compose.onNodeWithTag("recipe-import-apply").assertIsNotEnabled()
        compose.onNodeWithText("not in the file: choose one").assertIsDisplayed()
        tap("recipe-import-choice")
        compose.onNodeWithText(vm.recipeImport.value!!.rows.first().choice!!.options.first().name).performClick()
        compose.waitForIdle()
        tap("recipe-import-apply")
        VmHarness.idleUntil("the import") { vm.ui.value.brewLibrary.ownDocRecipes.size == 1 }
        val step = VmHarness.guidedBrew(vm).docEdits.stored(vm.ui.value.brewLibrary.ownDocRecipes.single().id)!!.toString()
        assertTrue(vm.ui.value.profiles.any { "\"${it.id}\"" in step }, step)
    }

    /** xBloom: stored whole, listed with the reason, never offered to Brew, and only deletable. */
    @Test
    fun `a recipe Crema can't make yet is listed and can be deleted`() {
        val vm = vm()
        picked(
            vm, "example.json",
            """{"id":"local-example","name":"Example filter","dose_g":15,"ratio":"1:16","water_ratio":240,"pour_count":1,""" +
                """"pours":[{"id":0,"volume_ml":240,"temperature_c":93,"pattern":1,"flow_rate":3,"pause_s":0}]}""",
        )
        tap("recipe-import-apply")
        VmHarness.idleUntil("the import") { vm.ui.value.brewLibrary.unusableRecipes.isNotEmpty() }
        val r = vm.ui.value.brewLibrary.unusableRecipes.single()
        assertEquals("Example filter" to "Crema can’t guide xBloom recipes yet", r.name to r.why)
        assertTrue(vm.ui.value.brewLibrary.ownDocRecipes.isEmpty() && vm.ui.value.brewLibrary.brewRecipes.none { it.id == r.id })
        assertNull(VmHarness.guidedBrew(vm).recipeDocJson(r.id))
        vm.deleteBrewRecipe(r.id)
        assertTrue(vm.ui.value.brewLibrary.unusableRecipes.isEmpty())
    }
}

private fun coreCall(fn: String, input: String): String = coffee.crema.core.recipeCall(fn, input)
