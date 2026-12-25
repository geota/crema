package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.BrewMode
import coffee.crema.core.BrewSelection
import coffee.crema.core.BrewSelectionKind
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * Brew's selection decides its mode (brew-modes spec §2, §4, §5) on Android,
 * through the core's BrewSelection functions: a recipe pick is Manual and
 * keeps the profile, a profile pick is Espresso, the selection survives a
 * restart. The locks while something is made: [RecipePicksVmTest].
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class BrewModeVmTest {
    private var store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun vm(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
        return vm
    }

    /** The app closed and opened again: a new view model over the same files. */
    private fun reopen(): MainViewModel {
        VmHarness.idle()
        store.clear()
        VmHarness.idle()
        store = ViewModelStore()
        return vm()
    }

    private fun MainViewModel.own() = VmHarness.ownState(this)

    /** What a load would see, through the same lock as a save. */
    private fun savedPrefs(): String =
        (coffee.crema.persist.SafeFile.load(java.io.File(VmHarness.app().filesDir, "prefs.json"), open = false) { it } as? coffee.crema.persist.SafeLoad.Loaded)
            ?.value.orEmpty()

    private fun MainViewModel.recipe() = own().builtinRecipes.first()

    private fun MainViewModel.profileId() = own().profiles.first().id

    @Test
    fun `a fresh install opens in Espresso`() {
        val vm = vm()
        assertNull(vm.own().activeRecipeId)
        assertEquals(BrewMode.Espresso, vm.own().brewView().mode)
        assertNull(vm.own().selectedRecipe())
    }

    @Test
    fun `a recipe pick is Manual and keeps the profile, a profile pick is Espresso`() {
        val vm = vm()
        val profile = vm.profileId()
        vm.setActiveProfile(profile)
        VmHarness.idle()
        val recipe = vm.recipe()

        vm.pickRecipe(recipe.id)
        VmHarness.idle()
        assertEquals(BrewSelection(BrewSelectionKind.Recipe, recipe.id), vm.own().brewView().selection)
        assertEquals(BrewMode.Manual, vm.ui.value.brewView().mode)
        assertEquals(recipe.id, vm.ui.value.selectedRecipe()?.id)
        assertEquals(profile, vm.own().activeProfileId, "Espresso's profile stays")

        vm.pickProfile(profile)
        VmHarness.idle()
        assertNull(vm.own().activeRecipeId)
        assertEquals(BrewSelection(BrewSelectionKind.Profile, profile), vm.own().brewView().selection)
    }

    @Test
    fun `the app reopens on the last selection`() {
        val first = vm()
        val recipe = first.recipe()
        first.pickRecipe(recipe.id)
        VmHarness.idleUntil("the recipe pick saved") { savedPrefs().contains("\"activeRecipeId\":\"${recipe.id}\"") }

        val again = reopen()
        assertEquals(recipe.id, again.own().activeRecipeId)
        assertEquals(BrewMode.Manual, again.own().brewView().mode)

        again.pickProfile(again.profileId())
        VmHarness.idleUntil("the profile pick saved") { !savedPrefs().contains("activeRecipeId\":\"") }
        assertEquals(BrewMode.Espresso, reopen().own().brewView().mode)
    }

    @Test
    fun `a deleted recipe falls back to Espresso`() {
        val vm = vm()
        val copy = assertNotNull(vm.duplicateBrewRecipe(vm.recipe().id))
        vm.pickRecipe(copy.id)
        assertEquals(BrewMode.Manual, vm.own().brewView().mode)
        vm.deleteBrewRecipe(copy.id)
        assertEquals(BrewMode.Espresso, vm.own().brewView().mode)
        assertNull(vm.own().selectedRecipe())
    }

    /** Web parity (#531): only Brew's picker leaves Manual; other profile changes update the profile. */
    @Test
    fun `a profile change outside Brew's picker keeps Manual, even at rest`() {
        val vm = vm()
        val recipe = vm.recipe()
        vm.pickRecipe(recipe.id)
        val other = vm.own().profiles.first { it.id != vm.own().activeProfileId }
        vm.setActiveProfile(other.id)
        VmHarness.idle()
        assertEquals(other.id, vm.own().activeProfileId, "the stored profile follows")
        assertEquals(recipe.id, vm.own().activeRecipeId)
        assertEquals(BrewMode.Manual, vm.own().brewView().mode)
    }

    /** A recipe made on Brew is what Brew brews next; one made in the Library isn't. */
    @Test
    fun `a recipe saved from Brew's editor is picked, one from the Library's isn't`() {
        val vm = vm()
        VmHarness.idleUntil("the boot") { VmHarness.library(vm).recipeRouteReadyNow }
        assertTrue(vm.recipeDocEdits.openByHand(coffee.crema.ui.recipes.RecipeDocOwner.PROFILES, "chemex"))
        val library = assertNotNull(vm.saveRecipeDoc())
        VmHarness.idle()
        assertTrue(vm.own().brewRecipes.any { it.id == library })
        assertNull(vm.own().activeRecipeId)

        assertTrue(vm.recipeDocEdits.openByHand(coffee.crema.ui.recipes.RecipeDocOwner.BREW, "chemex"))
        val brew = assertNotNull(vm.saveRecipeDoc())
        VmHarness.idle()
        assertEquals(brew, vm.own().activeRecipeId)
    }

    @Test
    fun `the hub's profile reaching this device keeps its recipe`() {
        val stored = coffee.crema.core.StoredBrewSelection(activeProfileId = "p1", activeRecipeId = "builtin:x")
        val next = BrewSelectionRules.followHub(stored, "p2")
        assertEquals(coffee.crema.core.StoredBrewSelection(activeProfileId = "p2", activeRecipeId = "builtin:x"), next)
    }
}
