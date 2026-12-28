package coffee.crema.ui.recipes

import android.app.Application
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.ContainerDraft
import coffee.crema.core.ContainerShape
import coffee.crema.core.HistoryChip
import coffee.crema.core.StepDetail
import coffee.crema.core.StepDetailSteamInner
import coffee.crema.core.StepKindName
import coffee.crema.core.SteamNotSet
import coffee.crema.core.SteamStepTime
import coffee.crema.core.SteamTimeSource
import coffee.crema.ui.HistoryChips
import coffee.crema.ui.MainUiState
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
import kotlin.test.assertNotNull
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
        assertEquals(listOf("Sample shot recipe"), vm.ui.value.brewLibrary.ownDocRecipes.map { it.name })
    }

    /** #1378: the pick shows and is stored; Automatic gives the icon back to the method; an unknown one marks no choice. */
    @Test
    fun `an icon is picked, stored, and given back to the method`() {
        val vm = vm()
        assertTrue(vm.recipeDocEdits.openByHand(RecipeDocOwner.PROFILES, "chemex"))
        compose.setContent { CremaTheme { RecipeDocEditorSheet(vm, owner = RecipeDocOwner.PROFILES) } }
        compose.waitForIdle()
        fun row(text: String) = compose.onNode(hasTestTag("recipe-doc-icon") and hasText(text, substring = true)).performScrollTo().assertExists()
        // By its action: a row scrolled to can end up under the footer.
        fun tap(tag: String) { compose.onNodeWithTag(tag).performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.OnClick); compose.waitForIdle() }
        fun shown() = compose.onNode(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(RecipeIconName) and hasAnyAncestor(hasTestTag("recipe-doc-icon-edit")), useUnmergedTree = true)
            .fetchSemanticsNode().config[RecipeIconName]
        row("Automatic")
        assertEquals("chemex", shown())
        tap("recipe-doc-icon")
        compose.onNodeWithTag("recipe-icon-auto").assertIsSelected()
        tap("recipe-icon-sun")
        compose.onNodeWithTag("recipe-icon-sun").assertIsSelected()
        compose.onNodeWithTag("recipe-icon-auto").assertIsNotSelected()
        compose.onNodeWithTag("recipe-icon-done").performClick()
        compose.waitForIdle()
        row("Morning")
        assertEquals("sun", shown())
        assertTrue(""""icon":{"type":"glyph","name":"sun"}""" in vm.recipeDocEdit.value!!.doc.toString(), vm.recipeDocEdit.value!!.doc.toString())
        tap("recipe-doc-icon-edit")
        tap("recipe-icon-auto")
        assertNull(vm.recipeDocEdit.value!!.view.icon)
        assertEquals("chemex", shown())
        assertEquals("Not in this version", recipeIconWords("teapot-9000"))
    }

    /** X68: water × the shot stops where a 60 g shot reaches 250 g; past it, the step keeps its value and says what runs. */
    @Test
    fun `water times the shot stops at 4_1 after a 60 g shot, and past it says it runs as 250 g`() {
        val vm = vm()
        vm.setActiveProfile(VmHarness.ownState(vm).profiles.first().id)
        assertTrue(vm.newRecipeDoc(RecipeDocOwner.PROFILES))
        compose.setContent { CremaTheme { RecipeDocEditorSheet(vm, owner = RecipeDocOwner.PROFILES) } }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-doc-add-shot").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-doc-step-done").performScrollTo().performClick()
        compose.waitForIdle()
        val shot = vm.recipeDocEdit.value!!.view.steps.single().id
        fun set(id: String, f: coffee.crema.core.StepField) =
            vm.recipeDocEdits.apply(coffee.crema.core.RecipeEditOp.SetStepField(coffee.crema.core.RecipeEditOpSetStepFieldInner(id, f)))
        set(shot, coffee.crema.core.StepField.ShotYield(coffee.crema.core.StepFieldShotYieldInner(coffee.crema.core.YieldTarget.Grams(60f))))
        vm.recipeDocEdits.apply(coffee.crema.core.RecipeEditOp.AddStep(coffee.crema.core.RecipeEditOpAddStepInner(coffee.crema.core.StepKindName.Water)))
        val water = vm.recipeDocEdit.value!!.view.steps.last().id
        set(water, coffee.crema.core.StepField.WaterAmount(coffee.crema.core.StepFieldWaterAmountInner(coffee.crema.core.WaterMode.TimesShot, 4f)))
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-doc-step-$water").performScrollTo().performClick()
        compose.waitForIdle()
        fun inSheet(m: androidx.compose.ui.test.SemanticsMatcher) = compose.onNode(m and hasAnyAncestor(hasTestTag("recipe-doc-step-sheet")), useUnmergedTree = true)
        inSheet(androidx.compose.ui.test.hasContentDescription("plus")).performScrollTo().performClick()
        compose.waitForIdle()
        assertTrue(""""value":4.1""" in vm.recipeDocEdit.value!!.doc.toString(), vm.recipeDocEdit.value!!.doc.toString())
        inSheet(hasText("Runs as 250 g")).assertDoesNotExist()

        // The shot's yield raised since: the step keeps its value and says what runs.
        set(water, coffee.crema.core.StepField.WaterAmount(coffee.crema.core.StepFieldWaterAmountInner(coffee.crema.core.WaterMode.TimesShot, 6f)))
        compose.waitForIdle()
        inSheet(hasText("Runs as 250 g")).performScrollTo().assertExists()
        assertTrue(""""value":6.0""" in vm.recipeDocEdit.value!!.doc.toString())
    }

    /** #1274: a dose saved above the range survives a look and a save, and says what runs. */
    @Test
    fun `a saved 35 g dose survives open, blur and save, and says it runs as 30 g`() {
        val vm = vm()
        vm.setActiveProfile(VmHarness.ownState(vm).profiles.first().id)
        assertTrue(vm.newRecipeDoc(RecipeDocOwner.PROFILES))
        compose.setContent { CremaTheme { RecipeDocEditorSheet(vm, owner = RecipeDocOwner.PROFILES) } }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-doc-add-shot").performScrollTo().performClick()
        compose.waitForIdle()
        val id = vm.recipeDocEdit.value!!.view.steps.single().id
        vm.recipeDocEdits.apply(
            coffee.crema.core.RecipeEditOp.SetStepField(
                coffee.crema.core.RecipeEditOpSetStepFieldInner(
                    id,
                    coffee.crema.core.StepField.ShotDoseG(coffee.crema.core.StepFieldShotDoseGInner(35f)),
                ),
            ),
        )
        compose.waitForIdle()
        fun inSheet(text: String) = compose.onNode(hasText(text) and hasAnyAncestor(hasTestTag("recipe-doc-step-sheet")), useUnmergedTree = true)
        inSheet("Runs as 30 g").performScrollTo().assertExists()
        inSheet("35.0").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNode(hasSetTextAction() and hasText("35") and hasAnyAncestor(hasTestTag("recipe-doc-step-sheet"))).performImeAction()
        compose.waitForIdle()
        assertTrue(""""doseG":35.0""" in vm.recipeDocEdit.value!!.doc.toString(), "a look is no edit")
        inSheet("Runs as 30 g").assertExists()

        compose.onNodeWithTag("recipe-doc-step-done").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag("recipe-doc-name")), useUnmergedTree = true)
            .performScrollTo().performTextInput("Sample dose recipe")
        compose.onNodeWithTag("recipe-doc-save").assertIsEnabled().performClick()
        compose.waitForIdle()
        VmHarness.idle()
        val saved = vm.ui.value.brewLibrary.ownDocRecipes.single { it.name == "Sample dose recipe" }
        assertTrue(vm.openRecipeDoc(RecipeDocOwner.PROFILES, saved.id))
        assertTrue(""""doseG":35.0""" in vm.recipeDocEdit.value!!.doc.toString(), "saved as it was")
    }

    /** #1274 review: a shot's ratio yield (an imported 1:2) shows and edits as a ratio, as on web. */
    @Test
    fun `a ratio yield stays a ratio in the step sheet`() {
        val vm = vm()
        vm.setActiveProfile(VmHarness.ownState(vm).profiles.first().id)
        assertTrue(vm.newRecipeDoc(RecipeDocOwner.PROFILES))
        compose.setContent { CremaTheme { RecipeDocEditorSheet(vm, owner = RecipeDocOwner.PROFILES) } }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-doc-add-shot").performScrollTo().performClick()
        compose.waitForIdle()
        val id = vm.recipeDocEdit.value!!.view.steps.single().id
        vm.recipeDocEdits.apply(
            coffee.crema.core.RecipeEditOp.SetStepField(
                coffee.crema.core.RecipeEditOpSetStepFieldInner(
                    id,
                    coffee.crema.core.StepField.ShotYield(coffee.crema.core.StepFieldShotYieldInner(coffee.crema.core.YieldTarget.Ratio(2f))),
                ),
            ),
        )
        compose.waitForIdle()
        compose.onNode(hasText("× dose") and hasAnyAncestor(hasTestTag("recipe-doc-step-sheet")), useUnmergedTree = true).performScrollTo().assertExists()
        compose.onNode(hasText("Follow the profile") and hasAnyAncestor(hasTestTag("recipe-doc-step-sheet")), useUnmergedTree = true).assertExists()
        val stored = vm.recipeDocEdit.value!!.doc.toString()
        assertTrue(""""yieldTarget":{"mode":"ratio","value":2.0""" in stored, stored)
    }

    /** #861: with a Motto 80 in Devices, a recipe keeps a preset and speeds for it. */
    @Test
    fun `a recipe keeps grinder settings for a Motto 80 in Devices`() {
        val vm = vm()
        vm.setActiveProfile(VmHarness.ownState(vm).profiles.first().id)
        assertTrue(vm.newRecipeDoc(RecipeDocOwner.PROFILES))
        compose.setContent { CremaTheme { RecipeDocEditorSheet(vm, owner = RecipeDocOwner.PROFILES) } }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-grinder-settings").assertDoesNotExist()
        assertNotNull(vm.addGrinder("", "bookoo-motto-80"))
        VmHarness.idle()
        // The facts are read at the next edit.
        compose.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag("recipe-doc-name")), useUnmergedTree = true)
            .performScrollTo().performTextInput("Sample")
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-grinder-settings", useUnmergedTree = true).performScrollTo().assertExists()
        compose.onNodeWithText("Not connected", useUnmergedTree = true).assertExists()
        compose.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag("BOOKOO Motto 80 grind rpm")), useUnmergedTree = true)
            .performScrollTo().performTextInput("1200")
        compose.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag("BOOKOO Motto 80 grind rpm")), useUnmergedTree = true)
            .performImeAction()
        compose.waitForIdle()
        val stored = vm.recipeDocEdit.value!!.doc.toString()
        assertTrue(""""grinderModel":"bookoo-motto-80"""" in stored && """"grindRpm":1200""" in stored, stored)
        assertEquals(listOf("bookoo-motto-80"), vm.recipeDocEdit.value!!.grinderModels())
    }

    /** X58(3): settings for a grinder Crema can't set stay visible, as a line, and Clear removes them. */
    @Test
    fun `settings for a grinder Crema can't set show with a Clear`() {
        val vm = vm()
        vm.setActiveProfile(VmHarness.ownState(vm).profiles.first().id)
        assertTrue(vm.newRecipeDoc(RecipeDocOwner.PROFILES))
        vm.recipeDocEdits.apply(
            coffee.crema.core.RecipeEditOp.SetGrinderSettings(coffee.crema.core.RecipeEditOpSetGrinderSettingsInner("niche-zero", "{\"grindRpm\":600}")),
        )
        compose.setContent { CremaTheme { RecipeDocEditorSheet(vm, owner = RecipeDocOwner.PROFILES) } }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-grinder-settings", useUnmergedTree = true).performScrollTo().assertExists()
        compose.onNodeWithText("Niche Zero", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Crema can't set this grinder · not sent", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("600 rpm", useUnmergedTree = true).assertExists()
        compose.onNodeWithTag("recipe-grinder-clear").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals(emptyList(), vm.recipeDocEdit.value!!.grinderModels())
        compose.onNodeWithTag("recipe-grinder-settings").assertDoesNotExist()
    }

    /** #856: a milk drink opens with its Steam step, whose sheet sets its milk, jug and time. */
    @Test
    fun `New recipe starts a flat white, and its Steam step takes a jug, a milk and a time`() {
        val vm = vm()
        vm.setActiveProfile(VmHarness.ownState(vm).profiles.first().id)
        vm.saveContainer(null, ContainerDraft("Example jug", 226f, 350f, ContainerShape.Jug))
        VmHarness.idleUntil("the jug") { vm.ui.value.containers.isNotEmpty() }
        val jug = vm.ui.value.containers.single()
        var opened = 0
        var open by mutableStateOf(true)
        compose.setContent {
            CremaTheme {
                if (open) NewRecipeSheet(vm, RecipeDocOwner.PROFILES, onClose = { open = false }, onOpened = { opened++ })
                RecipeDocEditorSheet(vm, owner = RecipeDocOwner.PROFILES)
            }
        }
        for (drink in listOf("White Americano", "Cortado", "Cappuccino", "Latte", "Hot chocolate", "Babyccino")) compose.onNodeWithText(drink).assertExists()
        compose.onNodeWithText("Flat white").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals(1, opened)
        compose.onNodeWithTag("new-recipe-sheet").assertDoesNotExist()
        val steam = { vm.recipeDocEdit.value!!.view.steps.single { it.kind == StepKindName.Steam } }
        fun detail() = (steam().detail as StepDetail.Steam).content
        fun tap(text: String) { compose.onNode(hasText(text) and hasAnyAncestor(hasTestTag("recipe-doc-step-sheet"))).performScrollTo().performClick(); compose.waitForIdle() }

        compose.onNodeWithText("130 g milk · Dairy · 12 s, the machine’s", substring = false).assertExists()
        compose.onNodeWithTag("recipe-doc-step-${steam().id}").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-step-jug").performScrollTo().performClick()
        compose.waitForIdle()
        tap("Example jug")
        assertEquals(jug.id, detail().vesselId)
        compose.onNodeWithTag("recipe-step-milk-type").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Oat").performClick()
        compose.waitForIdle()
        assertEquals("oat", detail().milk)
        tap("For a time")
        assertNull(detail().milkG)
        compose.onNodeWithTag("recipe-step-jug").assertDoesNotExist()
    }

    @Test
    fun `a step by milk shows the calibration's time, or its own time and why`() {
        val detail = StepDetailSteamInner(milkG = 130f, milkFinishC = 60f)
        var time by mutableStateOf(SteamStepTime(seconds = 31f, source = SteamTimeSource.Planned, finishC = 60f))
        var calibrate = 0
        compose.setContent { CremaTheme { Column { SteamStepRows(detail, time, MainUiState(), readOnly = false, onField = {}, onChooseJug = {}, onCalibrate = { calibrate++ }) } } }
        compose.onNodeWithText("≈ 31 s").assertExists()
        compose.onNodeWithTag("recipe-step-steam-time").assertDoesNotExist()
        time = SteamStepTime(seconds = 12f, source = SteamTimeSource.Machine, notSet = SteamNotSet.NotCalibrated, finishC = 60f)
        compose.onNodeWithTag("recipe-step-steam-time").assertExists()
        compose.onNodeWithTag("recipe-step-why").assertTextEquals("Not calibrated, so the milk can’t set the time yet. It steams for this time instead.")
        compose.onNodeWithText("Calibrate").performClick()
        assertEquals(1, calibrate)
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
