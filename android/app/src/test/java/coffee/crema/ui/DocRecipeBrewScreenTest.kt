package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.NotificationSource
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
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
 * A recipe only the recipe boot's runner brews (a machine step; #1066) on
 * Brew, both layouts, over a real VM and the real core: the picker lists it,
 * a pick shows the runner's ready card with its steps, and Start starts it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class DocRecipeBrewScreenTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val stage2 = Stage2Rule(enabled = true)

    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun tearDown() {
        VmHarness.end(store)
    }

    private val name = "Example shot"

    /** A recipe-boot session with a two-shot recipe stored, on a profile the library holds: its id. */
    private fun session(): Pair<MainViewModel, String> {
        VmHarness.boot = AppBootKind.Recipes
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        val held = VmHarness.ownState(vm).profiles.first().id
        val shot = { id: String ->
            """{"id":"$id","kind":"shot","profile":{"type":"profile","id":"$held","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""
        }
        val doc = """{"v":1,"id":"recipe:example-shot","name":"$name","steps":[${shot("s_shot0000")},${shot("s_shot0001")}],"createdAt":1,"updatedAt":1}"""
        val id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        VmHarness.idle()
        return vm to id
    }

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone picks a machine recipe from its dropdown and starts it from the runner`() {
        val (vm, id) = session()
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        // The strip opens the dropdown; the recipe is in its Recipes section.
        val profile = VmHarness.ownState(vm).activeProfile()?.name ?: "No profile loaded"
        compose.onNode(hasText(profile) and hasClickAction()).performClick()
        compose.waitForIdle()
        compose.onNodeWithText(name, useUnmergedTree = true).performClick()
        compose.waitForIdle()
        assertEquals(id, VmHarness.ownState(vm).activeRecipeId)
        // No method label for a recipe with no hand brew (the core's summary).
        compose.onNodeWithText("Steps", substring = true, useUnmergedTree = true).assertDoesNotExist()
        assertEquals(2, compose.onAllNodesWithText(name, useUnmergedTree = true).fetchSemanticsNodes().size, "the strip's title and the ready card's, no method after it")
        compose.onNodeWithTag("recipe-run-ready").assertExists()
        // The card lists the core's two steps.
        val steps = assertNotNull(vm.recipePreviewSteps(id))
        assertEquals(2, steps.size)
        assertEquals(2, compose.onAllNodesWithText(steps.first().label, useUnmergedTree = true).fetchSemanticsNodes().size)
        // Manual's foot: no Coffee.
        compose.onNodeWithText("Coffee").assertDoesNotExist()
        compose.onNodeWithText("Start", useUnmergedTree = true).assertExists()
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("the core's shot start ran") { vm.live.value.eventLog.any { "weight stop is off for this shot" in it } }
        assertEquals(id, VmHarness.ownState(vm).recipeRun.view?.recipeId)
    }

    @Test
    fun `the tablet's header shows a picked machine recipe and the runner brews it`() {
        val (vm, id) = session()
        vm.pickRecipe(id)
        VmHarness.idle()
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        // "Recipe" over the name, and its steps for a line: no method to show.
        assertEquals(2, compose.onAllNodesWithText("Recipe", ignoreCase = true, useUnmergedTree = true).fetchSemanticsNodes().size, "the header's eyebrow and the ready card's")
        compose.onNodeWithText("Shot → Shot", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Steps", substring = true, useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithTag("recipe-run-ready").assertExists()
        compose.onNodeWithTag("manual-edit-recipe").assertExists()
        compose.onNodeWithTag("recipe-main").assertExists()
    }

    @Test
    fun `a card has the core's method and numbers where it has a hand brew, else its steps`() {
        val (vm, id) = session()
        val held = VmHarness.ownState(vm).profiles.first().id
        val shot = """{"id":"s_shot0002","kind":"shot","profile":{"type":"profile","id":"$held","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""
        val brewed = """{"v":1,"id":"recipe:example-mixed","name":"Example mixed","steps":[$shot],""" +
            """"brew":{"method":"v60","doseG":15,"water":{"mode":"ratio","value":16}},"createdAt":2,"updatedAt":2}"""
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(brewed))
        VmHarness.idle()
        val docs = VmHarness.ownState(vm).brewLibrary.docRecipes.associateBy { it.id }
        val machine = assertNotNull(docs[id])
        assertNull(machine.methodName, "no hand brew, no method label")
        assertNull(machine.brewLine)
        assertEquals("Shot → Shot", machine.stepChain)
        assertEquals("Shot → Shot", machine.pickerMeta)
        assertEquals(coffee.crema.brew.methodIcon(null), machine.icon)
        val mixed = assertNotNull(docs["recipe:example-mixed"])
        assertEquals(coffee.crema.brew.methodLabel("v60"), mixed.methodName)
        assertEquals(coffee.crema.brew.methodIcon("v60"), mixed.icon, "its method's icon")
        assertEquals("15 g · 240 g water", mixed.brewLine)
    }

    @Test
    fun `Duplicate copies a stored recipe document and opens the copy`() {
        val (vm, id) = session()
        vm.duplicateStoredRecipeDoc(coffee.crema.ui.recipes.RecipeDocOwner.PROFILES, id)
        VmHarness.idle()
        val docs = VmHarness.ownState(vm).brewLibrary.docRecipes
        val copy = assertNotNull(docs.firstOrNull { it.id != id })
        assertEquals("$name (copy)", copy.name)
        assertEquals("Shot → Shot", copy.stepChain)
        assertEquals(copy.id, vm.recipeDocEdit.value?.view?.id, "the editor opens on the copy")
        assertTrue(docs.any { it.id == id }, "the original stays")
    }
}
