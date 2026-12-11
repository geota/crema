package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.brew.RecipeFileStore
import coffee.crema.brew.RecipeLibraryStore
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The real ViewModel on a device from before R12 (recipes-unified §8): its
 * guided brews are migrated at startup and today's screens read them as
 * before, the migration notice is in the UI state until one dismissal hides
 * it, and the runner reads a recipe in the unified shape.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeLibraryVmTest {
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private val files get() = VmHarness.app().filesDir

    @Test
    fun `an old store is migrated at startup, with its notice, and one dismissal hides it`() {
        File(files, RecipeFileStore.FILE_NAME).writeText(File("../../core/de1-domain/tests/fixtures/recipes/android-brew-recipes.json").readText())
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe migration") { VmHarness.ownState(vm).brewLibrary.migrationNotice != null }

        val own = VmHarness.ownState(vm)
        assertEquals(3, own.recipeMigrationNotice)
        assertEquals(4, own.brewRecipes.size, "every guided brew, the deleted one as a tombstone")
        assertEquals(A1, own.lastRecipeByMethod["aeropress"], "the old pointer, as a last-used time")
        assertEquals(A1, vm.defaultBrewRecipeFor("aeropress")?.id)
        assertEquals(setOf("builtin:hoffmann-moka"), own.hiddenBuiltinRecipes)
        assertTrue(File(files, RecipeLibraryStore.LIBRARY_FILE).exists())

        // The runner's JSON: the stored row, or a built-in in the new shape.
        val doc = Json.parseToJsonElement(assertNotNull(vm.recipeDocJson(A1))).jsonObject
        assertEquals(A1, doc["id"]!!.jsonPrimitive.content)
        assertNotNull(doc["v"])
        assertNotNull(vm.recipeDocJson("builtin:hoffmann-1-cup-v60"))

        vm.dismissRecipeMigrationNotice()
        assertNull(VmHarness.ownState(vm).recipeMigrationNotice)
        VmHarness.idleUntil("the notice's file to go") { !File(files, RecipeLibraryStore.NOTICE_FILE).exists() }
        assertFalse(File(files, RecipeLibraryStore.NOTICE_FILE).exists())
    }

    private companion object {
        const val A1 = "recipe:0193a1b2-0000-7000-8000-00000000a001"
    }
}
