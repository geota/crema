package coffee.crema.ui

import android.app.Application
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performScrollToNode
import androidx.lifecycle.ViewModelStore
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import coffee.crema.ui.phone.PhoneProfilesScreen
import coffee.crema.ui.recipes.RecipeDocOwner
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.screens.ProfilesScreen
import coffee.crema.ui.theme.CremaTheme
import kotlinx.serialization.json.Json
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
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * The built-in drinks (#1488) over a real VM and the real core: listed after
 * the person's own, read-only, hidden and shown again, their shot on the
 * bag's linked profile, else the one selected on Brew.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class BuiltinDrinksVmTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() = VmHarness.end(store)

    /** Bags "a" (active) and "b", and the recipe boot. */
    private fun session(): MainViewModel {
        java.io.File(VmHarness.app().filesDir, "beanLibrary.json").writeText(
            coreJson.encodeToString(
                coffee.crema.beans.BeanLibrary.serializer(),
                coffee.crema.beans.BeanLibrary(
                    listOf("a", "b").map { coffee.crema.beans.newBean("Bag $it", null, null, null, 0L).copy(id = it, updatedAt = 1L) },
                    activeBeanId = "a",
                ),
            ),
        )
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        return vm
    }

    private fun own(vm: MainViewModel) = VmHarness.ownState(vm)
    private fun shotProfile(vm: MainViewModel, id: String): String =
        Json.parseToJsonElement(assertNotNull(vm.recipeDocJson(id))).jsonObject["steps"]!!.jsonArray
            .map { it.jsonObject }.first { it["kind"]!!.jsonPrimitive.content == "shot" }["profile"]!!.jsonObject["id"]!!.jsonPrimitive.content

    /** Everything Brew's ready card says. */
    private fun ready(vm: MainViewModel, id: String): String =
        assertNotNull(vm.recipeReadyView(id)).steps.toString()

    @Test
    fun `the drinks come after the person's own, and a copy is what an edit opens`() {
        val vm = session()
        val doc = """{"v":1,"id":"recipe:own","name":"Americano","steps":[{"id":"s_cup00000","kind":"instruction","text":"Warm the cup"}],"createdAt":1,"updatedAt":1}"""
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        VmHarness.idle()
        val rows = own(vm).pickerDocRecipes()
        assertEquals("recipe:own", rows.first().id)
        assertEquals(17, rows.count { it.builtin })
        assertEquals(2, rows.count { it.name == "Americano" }, "both stay")
        assertEquals(13, own(vm).builtinRecipes.size, "the hand brews don't change")
        rows.filter { it.builtin }.forEach { assertTrue(!it.notes.isNullOrBlank() && it.picked != null, it.name) }

        vm.editRecipeDoc(RecipeDocOwner.PROFILES, AMERICANO)
        val open = assertNotNull(vm.recipeDocEdits.state.value)
        assertEquals("Americano (copy)", open.view.name)
        assertFalse(open.view.readOnly)
        VmHarness.idle()
        assertEquals(2, own(vm).pickerDocRecipes().count { !it.builtin })
        assertEquals(setOf("recipe:own", open.id), VmHarness.guidedBrew(vm).recipes.ownIds().toSet(), "a built-in is never stored")
    }

    /** X108: a star on a read-only drink, from its card or the editor's switch, leads the picker; the copy has none. */
    @Test
    fun `a favorite drink leads the picker and its copy is not one`() {
        val vm = session()
        vm.toggleRecipeFavorite(ESPRESSO)
        VmHarness.idle()
        val lib = own(vm).brewLibrary
        assertEquals(setOf(ESPRESSO), lib.favoriteRecipes)
        assertEquals(ESPRESSO, lib.libraryOrder?.first())
        assertEquals(ESPRESSO, own(vm).pickerDocRecipes().first().id)
        assertEquals(ESPRESSO, lib.phonePicker?.first())
        assertEquals(1u, vm.nextRecipePinRank())
        vm.editRecipeDoc(RecipeDocOwner.PROFILES, ESPRESSO)
        assertEquals(null, assertNotNull(vm.recipeDocEdits.state.value).view.details.pinRank)
        vm.toggleRecipeFavorite(ESPRESSO)
        VmHarness.idle()
        assertTrue(own(vm).brewLibrary.favoriteRecipes.isEmpty())
    }

    @Test
    fun `its shot follows the bag's profile, else Brew's, and a copy keeps the one it had`() {
        val vm = session()
        val (first, second, third) = own(vm).profiles
        vm.setActiveProfile(first.id)
        VmHarness.idle()
        assertEquals(first.id, shotProfile(vm, AMERICANO))
        assertTrue(first.name in ready(vm, AMERICANO), "the ready card names it")
        vm.editRecipeDoc(RecipeDocOwner.PROFILES, AMERICANO)
        val copy = assertNotNull(vm.recipeDocEdits.state.value).id

        vm.updateBean("a", "") { it.copy(linkedProfileId = second.id) }
        VmHarness.idle()
        vm.setActiveProfile(third.id)
        VmHarness.idle()
        assertEquals(third.id, own(vm).activeProfileId)
        assertEquals(second.id, shotProfile(vm, AMERICANO), "the bag's goes first")
        assertEquals(second.id, own(vm).brewLibrary.drinkProfiles.bean?.id, "what the ready card is read again on")
        assertEquals(first.id, shotProfile(vm, copy))
    }

    @Test
    fun `Save with a drink on Brew is a named copy, and the profile is never written`() {
        val vm = session()
        val profile = own(vm).profiles.first()
        vm.setActiveProfile(profile.id)
        VmHarness.idle()
        assertTrue(vm.pickRecipe(ESPRESSO))
        VmHarness.idle()
        vm.setCupValue(coffee.crema.core.CupField.Yield, 41.0)
        VmHarness.settleCup(vm)
        val plan = own(vm).quickSavePlan()
        assertTrue(plan.enabled && plan.needsName && !plan.writesRecipe)
        assertEquals(null, plan.offersSaveToProfile)
        assertEquals("Espresso (copy)", plan.copyNameSeed)
        val profiles = own(vm).profiles.map { it.id to it.yieldOut }
        VmHarness.onMain("the save") { vm.quickSave("Example espresso", toProfile = false) }
        VmHarness.settleCup(vm)
        VmHarness.idle()
        assertEquals(profiles, own(vm).profiles.map { it.id to it.yieldOut })
        val copy = own(vm).pickerDocRecipes().single { it.name == "Example espresso" }
        assertEquals(profile.id, shotProfile(vm, copy.id))
        assertTrue("41" in assertNotNull(vm.recipeDocJson(copy.id)))
    }

    @Test
    fun `the ready card on Brew names the profile, and follows it`() {
        val vm = session()
        val (first, second) = own(vm).profiles
        vm.setActiveProfile(first.id)
        VmHarness.idle()
        assertTrue(vm.pickRecipe(AMERICANO))
        VmHarness.idle()
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-run-ready").assertExists()
        compose.onNodeWithText("Duplicate to edit", useUnmergedTree = true).assertExists()
        compose.onNode(hasText(first.name) and hasAnyAncestor(hasTestTag("recipe-run-ready")), useUnmergedTree = true).assertExists()
        vm.updateBean("a", "") { it.copy(linkedProfileId = second.id) }
        VmHarness.idle()
        compose.waitForIdle()
        compose.onNode(hasText(second.name) and hasAnyAncestor(hasTestTag("recipe-run-ready")), useUnmergedTree = true).assertExists()
    }

    /** The curve and tiles of a drink's shot: Brew's profile as it is picked or edited, the armed run's too. */
    @Test
    fun `the ready card's shot follows the profile, armed too`() {
        val vm = session()
        val (first, second) = own(vm).profiles
        vm.setActiveProfile(first.id)
        VmHarness.idle()
        assertTrue(vm.pickRecipe(AMERICANO))
        VmHarness.settleCup(vm)
        var shown: RecipeShot? = null
        compose.setContent {
            val ui by vm.ui.collectAsState()
            shown = coffee.crema.ui.brewlog.rememberRecipeShotPreview(vm, ui, ui.selectedDocRecipe()!!)
        }
        fun shows(name: String) {
            VmHarness.settleCup(vm)
            compose.waitForIdle()
            assertEquals(name, shown?.profile?.name)
            assertEquals(vm.recipeShotPreview(AMERICANO), shown)
        }
        shows(first.name)
        vm.updateBean("a", "") { it.copy(linkedProfileId = second.id) }
        shows(second.name)
        assertTrue(VmHarness.onMain("arm") { vm.recipeRun.arm(AMERICANO, startOnPour = false) })
        shows(second.name)
        vm.updateBean("a", "") { it.copy(linkedProfileId = first.id) }
        shows(first.name)
    }

    @Test
    fun `a hidden drink leaves the lists and is still hidden after a restore`() {
        val vm = session()
        vm.setBuiltinRecipeHidden(AMERICANO, true)
        VmHarness.idle()
        assertFalse(own(vm).pickerDocRecipes().any { it.id == AMERICANO })
        assertEquals(1, own(vm).brewLibrary.hiddenRecipeCount)
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        vm.setBuiltinRecipeHidden(AMERICANO, false)
        VmHarness.idle()
        assertTrue(own(vm).pickerDocRecipes().any { it.id == AMERICANO })
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        VmHarness.idle()
        assertEquals(setOf(AMERICANO), own(vm).hiddenBuiltinRecipes)
        assertFalse(own(vm).pickerDocRecipes().any { it.id == AMERICANO })
    }

    @Test
    fun `the phone's picker lists the selected one, then those made last, and a hidden one while it is on Brew`() {
        val vm = session()
        fun rows() = own(vm).let { s ->
            s.phoneRecipeRows(coffee.crema.ui.brewlog.recentBrewRecipes(s, null), s.pickerDocRecipes(), s.activeRecipeId)
                .map { (it as? DocRecipe)?.id ?: (it as coffee.crema.core.BrewRecipe).id }
        }
        assertEquals(emptyList(), rows(), "nothing pinned or made")
        vm.setActiveProfile(own(vm).profiles.first().id)
        VmHarness.idle()
        assertTrue(vm.pickRecipe(AMERICANO))
        VmHarness.idle()
        assertEquals(listOf(AMERICANO), rows())
        assertTrue(vm.pickRecipe(ESPRESSO))
        VmHarness.idle()
        assertEquals(listOf(ESPRESSO), rows(), "a pick alone isn't a recent one")
        VmHarness.guidedBrew(vm).touchRecipe(AMERICANO)
        VmHarness.idle()
        assertEquals(listOf(ESPRESSO, AMERICANO), rows())
        vm.setBuiltinRecipeHidden(ESPRESSO, true)
        VmHarness.idle()
        assertEquals(listOf(ESPRESSO, AMERICANO), rows(), "hidden, and on Brew")
        assertTrue(vm.pickRecipe(AMERICANO))
        VmHarness.idle()
        assertEquals(listOf(AMERICANO), rows())
        assertFalse(own(vm).pickerDocRecipes().any { it.id == ESPRESSO })
    }

    @Test
    fun `without a profile the core says so`() {
        val doc = coffee.crema.core.recipeCall("builtin_drinks", "{}")
        val americano = Json.parseToJsonElement(doc).jsonArray.first { it.jsonObject["id"]!!.jsonPrimitive.content == AMERICANO }
        val issues = coffee.crema.core.recipeCall("validate_recipe", """{"doc":$americano,"facts":{}}""")
        assertTrue("Pick a profile first: the shot needs one" in issues, issues)
    }

    @Test
    fun `the tablet's library shows a drink with its line`() = library(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone's library shows a drink with its line`() = library(phone = true)

    private fun library(phone: Boolean) {
        val vm = session()
        compose.setContent {
            CremaTheme {
                if (phone) PhoneProfilesScreen(vm, onNav = {}, onConnect = {}, filter = NavRestore.FILTER_RECIPES)
                else ProfilesScreen(vm, onNav = {}, onConnect = {}, filter = NavRestore.FILTER_RECIPES)
            }
        }
        compose.waitForIdle()
        compose.onNode(hasScrollToNodeAction() and SemanticsMatcher.keyIsDefined(SemanticsProperties.VerticalScrollAxisRange))
            .performScrollToNode(hasText("Small, strong, silky milk"))
        compose.onNodeWithText("Small, strong, silky milk").assertIsDisplayed()
    }

    private companion object {
        const val ESPRESSO = "builtin:drink-espresso"
        const val AMERICANO = "builtin:drink-americano"
    }
}
