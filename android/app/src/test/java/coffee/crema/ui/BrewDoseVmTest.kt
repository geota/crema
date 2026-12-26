package coffee.crema.ui

import android.app.Application
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.CupDoseFrom
import coffee.crema.core.CupField
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.JsonObject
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
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** This cup's dose for a hand brew (#1215, designs/brew-dose), over a real VM and the real core. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class BrewDoseVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() = VmHarness.end(store)

    private val id = "recipe:pour"

    /** Brew with "Example pour-over" picked: 15 g, 250 g in two pours. */
    private fun picked(recipe: String = id): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        store(vm, id, "Example pour-over")
        store(vm, "recipe:other", "Example other")
        pick(vm, recipe)
        return vm
    }

    private fun store(vm: MainViewModel, id: String, name: String) {
        val doc = """{"v":1,"id":"$id","name":"$name","brew":{"method":"pourover","doseG":15,"water":{"mode":"grams","value":250}},
            "steps":[{"id":"s_bloom001","kind":"bloom","target":{"mode":"total","g":50},"durationS":30},
            {"id":"s_pour0001","kind":"pour","target":{"mode":"total","g":250}}],"createdAt":1,"updatedAt":1}"""
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        settle(vm)
    }

    private fun pick(vm: MainViewModel, id: String) {
        assertTrue(vm.pickRecipe(id))
        settle(vm)
        VmHarness.idleUntil("its dose") { settle(vm); own(vm).recipeRun.dose?.recipeId == id }
    }

    private fun own(vm: MainViewModel) = VmHarness.ownState(vm)

    private fun settle(vm: MainViewModel) {
        VmHarness.idle()
        VmHarness.onMain("the taps") { vm.recipeRun.inTurn {} }
        VmHarness.settleCup(vm)
    }

    private fun dose(vm: MainViewModel) = assertNotNull(own(vm).brewDose()).view

    private fun type(vm: MainViewModel, g: Double?, keep: Boolean? = null) {
        vm.setBrewDose(assertNotNull(own(vm).brewDose()), g, keep)
        settle(vm)
    }

    private fun json(vm: MainViewModel, id: String): JsonObject =
        coreJson.parseToJsonElement(assertNotNull(VmHarness.guidedBrew(vm).recipeDocJson(id))).jsonObject

    private fun doseAndWater(o: JsonObject) = o["brew"]!!.jsonObject.let {
        it["doseG"]!!.jsonPrimitive.content.toFloat() to it["water"]!!.jsonObject["value"]!!.jsonPrimitive.content.toFloat()
    }

    @Test
    fun `a typed dose scales the water, or keeps it, for this cup`() {
        val vm = picked()
        assertEquals(15f to 250f, dose(vm).let { it.g to it.waterG })
        assertNull(vm.cupView()?.brewItem)
        type(vm, 20.0)
        assertEquals(Triple(20f, 333f, CupDoseFrom.Typed), dose(vm).let { Triple(it.g, it.waterG, it.from) })
        assertEquals("Keep 250 g" to true, dose(vm).waterAction?.let { it.label to it.keepWater })
        type(vm, 20.0, keep = true)
        assertEquals(250f, dose(vm).waterG)
        type(vm, 21.0)
        assertEquals(250f, dose(vm).waterG, "the water stays kept while the dose changes")
        val item = assertNotNull(vm.cupView()?.brewItem)

        vm.resetBrewDose(item); settle(vm)
        assertEquals(15f to 250f, dose(vm).let { it.g to it.waterG })
        val undo = assertNotNull(own(vm).cupResetUndo)
        vm.undoCupReset(undo.seq); settle(vm)
        assertEquals(21f to 250f, dose(vm).let { it.g to it.waterG })
        assertEquals(15f to 250f, doseAndWater(json(vm, id)), "the recipe is as it was")
    }

    @Test
    fun `picking another recipe ends the dose, and Undo brings both back`() {
        val vm = picked()
        type(vm, 20.0)
        pick(vm, "recipe:other")
        assertEquals(15f, dose(vm).g)
        val undo = assertNotNull(own(vm).cupPickUndo)
        assertTrue("Example other" in undo.message && "20 g" in undo.message, undo.message)
        vm.undoCupPick(undo.seq); settle(vm)
        VmHarness.idleUntil("the recipe back") { settle(vm); own(vm).recipeRun.dose?.let { it.recipeId == id && it.view.g == 20f } == true }
    }

    /** Only the pick itself offers it: a dose that ends later is a Reset, not a pick. */
    @Test
    fun `a dose reset after a pick offers no pick's Undo`() {
        val vm = picked()
        pick(vm, "recipe:other")
        type(vm, 18.0)
        assertNull(own(vm).cupPickUndo)
        vm.resetAllCup(); settle(vm)
        assertEquals(15f, dose(vm).g)
        assertNull(own(vm).cupPickUndo)
    }

    @Test
    fun `Save writes your recipe, and a built-in's copy under the name asked`() {
        val vm = picked()
        type(vm, 20.0)
        assertEquals("Save to Example pour-over" to false, own(vm).quickSavePlan().let { it.label to it.needsName })
        vm.quickSave(); settle(vm)
        assertEquals(20f to 333f, doseAndWater(json(vm, id)))
        assertNull(vm.cupView()?.brewItem, "nothing left to save")
        vm.undoQuickSave(assertNotNull(own(vm).quickSaveUndo).seq); settle(vm)
        assertEquals(15f to 250f, doseAndWater(json(vm, id)))

        val builtin = coffee.crema.brew.BUILTIN_BREW_RECIPES.first()
        pick(vm, builtin.id)
        type(vm, builtin.doseG + 5.0)
        val plan = own(vm).quickSavePlan()
        assertTrue(plan.needsName && plan.recipe?.copy == true)
        val pickNotice = own(vm).cupPickUndo?.seq
        vm.quickSave("Example copy", toProfile = false); settle(vm)
        val copy = assertNotNull(own(vm).selectedRecipeId())
        VmHarness.idleUntil("the copy on Brew") { settle(vm); own(vm).recipeRun.dose?.recipeId == copy }
        assertEquals("Example copy", json(vm, copy)["name"]!!.jsonPrimitive.content)
        assertEquals(builtin.doseG + 5f, doseAndWater(json(vm, copy)).first)
        assertEquals(pickNotice, own(vm).cupPickUndo?.seq, "leaving the built-in lost nothing")
        assertEquals(CupDoseFrom.Recipe, dose(vm).from)
    }

    /** With shot values changed too, "Save to profile instead…" is not the recipe's copy. */
    @Test
    fun `the name asked for a profile's copy never names a recipe's`() {
        val vm = picked(coffee.crema.brew.BUILTIN_BREW_RECIPES.first().id)
        vm.setCupValue(CupField.Yield, 41.0); settle(vm)
        type(vm, 20.0)
        assertEquals(true, own(vm).quickSavePlan().offersSaveToProfile)
        val recipes = own(vm).pickerDocRecipes().size
        vm.quickSave("Example profile"); settle(vm)
        assertEquals(41f, own(vm).profiles.first { it.name == "Example profile" }.yieldOut)
        assertEquals(recipes, own(vm).pickerDocRecipes().size)
    }

    @Test
    fun `once the pours began the dose is refused, and says why`() {
        val vm = picked()
        type(vm, 20.0)
        assertTrue(VmHarness.onMain("the arm") { vm.recipeRun.arm(id) })
        settle(vm)
        assertEquals(20f, own(vm).recipeRun.view?.brewDose?.g, "the run has it")
        vm.recipeAct(RunActionKind.Start); settle(vm)
        VmHarness.idleUntil("the bloom") { settle(vm); own(vm).recipeRun.view?.phase == RunPhase.Running }
        val locked = assertNotNull(own(vm).brewDose())
        assertEquals(false, locked.view.open)
        assertNotNull(locked.view.lockedLine)
        type(vm, 25.0)
        VmHarness.idleUntil("the refusal") { own(vm).userMessages.isNotEmpty() }
        assertEquals("The brew has started, so its coffee can’t change now", own(vm).userMessages.last())
        assertEquals(20f, own(vm).recipeRun.view?.brewDose?.g)
    }

    private fun screen(phone: Boolean) {
        val vm = picked()
        compose.setContent {
            coffee.crema.ui.theme.CremaTheme {
                if (phone) coffee.crema.ui.phone.PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else coffee.crema.ui.screens.BrewScreen(vm, onNav = {}, onConnect = {})
            }
        }
        compose.onNodeWithTag("brew-dose").performScrollTo().assertIsDisplayed()
        type(vm, 20.0)
        compose.waitForIdle()
        compose.onNodeWithText("Back to 15 g").performScrollTo().assertIsDisplayed()
        // The tablet's header line follows; the phone's header has no numbers.
        if (!phone) compose.onNodeWithText("20 g · 333 g water", substring = true).assertExists()
        compose.onNode(hasText("This cup", substring = true) and hasClickAction()).assertExists()
        compose.onNodeWithText("Keep 250 g").performScrollTo().performClick()
        settle(vm); compose.waitForIdle()
        assertEquals(250f, dose(vm).waterG)
        compose.onNodeWithText("Scale to 333 g").performScrollTo().performClick()
        settle(vm); compose.waitForIdle()
        assertEquals(333f, dose(vm).waterG)
        compose.onNodeWithText("Back to 15 g").performScrollTo().performClick()
        settle(vm); compose.waitForIdle()
        assertEquals(15f, dose(vm).g)
        compose.onNode(hasText("This cup", substring = true) and hasClickAction()).assertDoesNotExist()

        // A built-in's Save asks for the recipe's name.
        pick(vm, coffee.crema.brew.BUILTIN_BREW_RECIPES.first().id)
        type(vm, 21.0)
        compose.waitForIdle()
        compose.onNode(hasText("This cup", substring = true) and hasClickAction()).performClick()
        compose.onNodeWithText("Save copy…").assertIsDisplayed()
        // The name dialog's field never lets Compose idle at a phone's size under Robolectric.
        if (phone) return
        compose.onNodeWithText("Save copy…").performClick()
        compose.onNodeWithText("Recipe name", useUnmergedTree = true).assertExists()
        compose.onNode(hasSetTextAction() and hasText("(copy)", substring = true)).performTextReplacement("Example copy")
        compose.onNode(hasText("Save") and hasClickAction()).performClick()
        settle(vm)
        val copy = assertNotNull(own(vm).selectedRecipeId())
        assertEquals("Example copy", json(vm, copy)["name"]!!.jsonPrimitive.content)
    }

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone's Brew types the dose`() = screen(phone = true)

    @Test
    @Config(qualifiers = "w1280dp-h800dp-land")
    fun `the tablet's Brew types the dose`() = screen(phone = false)
}
