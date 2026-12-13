package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
import coffee.crema.ui.recipes.RecipeDocOwner
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNull

/**
 * Save as recipe from a lone shot: the plan has one part (the Shot step), so
 * there is nothing to choose and the Includes sheet is skipped; the recipe
 * opens in the editor straight away.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SaveAsRecipeVmTest {
    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    @Test
    fun `a lone shot skips the Includes sheet and opens the editor`() {
        val dir = VmHarness.app().filesDir
        File(dir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(emptyList(), emptyList(), null)))
        val shot = StoredShot(id = "shot-1", completedAtMs = 1_700_000_000_100, durationMs = 30_000, profileId = "profile:example", profileName = "Example")
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(listOf(shot)) }
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)

        var opened = 0
        VmHarness.onMain("save as") { vm.startSaveAsRecipe(RecipeDocOwner.HISTORY, "shot-1") { opened++ } }
        VmHarness.idleUntil("the editor opened") { vm.recipeDocEdit.value != null }
        assertEquals(1, opened)
        assertNull(vm.saveAsRecipe.value, "no Includes sheet")
        assertEquals(RecipeDocOwner.HISTORY, vm.recipeDocEdit.value?.owner)
    }
}
