package coffee.crema.ui.recipes

import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.HistoryChip
import coffee.crema.ui.HistoryChips
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.VmHarness
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The step editor (R11) on the tablet's side sheet, over a real VM and the
 * real core: a new recipe gets a Shot step from the active profile, its
 * sheet opens, a name lands through the core, and Save lists it in the
 * Library. And the History chips switch the list.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class RecipeDocEditorScreenTest {
    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()

    @After
    fun tearDown() {
        VmHarness.end(store)
    }

    private fun vm(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.appStart(vm)
        return vm
    }

    @Test
    fun `a new recipe takes a Shot step, a name and Save, and the Library lists it`() {
        val vm = vm()
        vm.setActiveProfile(VmHarness.ownState(vm).profiles.first().id)
        assertTrue(vm.newRecipeDoc(RecipeDocOwner.PROFILES))
        compose.setContent { CremaTheme { RecipeDocEditorSheet(vm, owner = RecipeDocOwner.PROFILES) } }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-doc-editor").assertExists()

        compose.onNodeWithTag("recipe-doc-add-shot").performScrollTo().performClick()
        compose.waitForIdle()
        // The new step's sheet opens on it.
        compose.onNodeWithTag("recipe-doc-step-sheet").assertExists()
        compose.onNodeWithTag("recipe-doc-step-done").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals(1, vm.recipeDocEdit.value!!.view.steps.size)

        compose.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag("recipe-doc-name")), useUnmergedTree = true)
            .performScrollTo().performTextInput("Sample shot recipe")
        compose.waitForIdle()
        assertEquals("Sample shot recipe", vm.recipeDocEdit.value!!.view.name)

        compose.onNodeWithTag("recipe-doc-save").assertIsEnabled().performClick()
        compose.waitForIdle()
        VmHarness.idle()
        assertNull(vm.recipeDocEdit.value, "Save closes the editor")
        assertEquals(listOf("Sample shot recipe"), vm.ui.value.brewLibrary.docRecipes.map { it.name })
    }

    @Test
    fun `the History chips pick All, Shots or Recipes`() {
        compose.setContent {
            CremaTheme {
                var chip by remember { mutableStateOf(HistoryChip.ALL) }
                HistoryChips(chip, { chip = it })
                androidx.compose.material3.Text("chip:${chip.name}")
            }
        }
        compose.onNodeWithText("chip:ALL").assertExists()
        compose.onNode(hasText("Recipes")).performClick()
        compose.onNodeWithText("chip:RECIPES").assertExists()
        compose.onNode(hasText("Shots")).performClick()
        compose.onNodeWithText("chip:SHOTS").assertExists()
    }
}
