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
        compose.onNodeWithText("$name · Steps").assertExists()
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
        compose.onNodeWithText("Recipe · Steps", ignoreCase = true, useUnmergedTree = true).assertExists()
        compose.onNodeWithTag("recipe-run-ready").assertExists()
        compose.onNodeWithTag("manual-edit-recipe").assertExists()
        compose.onNodeWithTag("recipe-main").assertExists()
    }
}
