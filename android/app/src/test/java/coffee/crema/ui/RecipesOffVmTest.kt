package coffee.crema.ui

import android.app.Application
import android.database.sqlite.SQLiteDatabase
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.MachineState
import coffee.crema.core.NotificationSource
import coffee.crema.history.HistoryHealth
import coffee.crema.history.HistoryStore
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.recipes.RecipeDocOwner
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Before
import org.junit.Rule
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
 * Starts on which the shot history can't hold a recipe run (#860): recipes
 * are there to see, pick and edit, none starts, and Brew says why. There is
 * no other way to brew one.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipesOffVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    @get:Rule val compose = createComposeRule()
    private var store = ViewModelStore()
    private val dir get() = VmHarness.app().filesDir
    private val marker get() = File(dir, HistoryStore.SQLITE_MARKER_NAME)
    private val database get() = File(File(dir, HistoryStore.SQLITE_DIR), "history.db")

    @Before fun open() = SafeFile.openAllForTest()

    @After fun tearDown() = VmHarness.end(store)

    /** The app as built, once its boot is decided. */
    private fun start(): MainViewModel {
        VmHarness.boot = null
        return VmHarness.build(store).also { vm ->
            VmHarness.awaitStartupLoaded(vm)
            VmHarness.idleUntil("the boot") { run(vm).off != null || VmHarness.library(vm).recipeRouteReadyNow }
            VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        }
    }

    /** A history that has opened once, [between], and the next start. */
    private fun startAfter(between: () -> Unit): MainViewModel {
        assertNull(run(start()).off)
        VmHarness.end(store)
        store = ViewModelStore()
        between()
        return start()
    }

    private fun closed() = startAfter { assertTrue(marker.delete() && marker.mkdirs(), "a directory: its read fails with an I/O error") }

    private fun run(vm: MainViewModel) = VmHarness.ownState(vm).recipeRun

    private fun line(vm: MainViewModel) = VmHarness.ownState(vm).recipesOffLine()

    private fun setMeta(key: String) =
        SQLiteDatabase.openDatabase(database.path, null, SQLiteDatabase.OPEN_READWRITE).use { it.execSQL("UPDATE meta SET value = '999' WHERE key = '$key'") }

    /** Off for [why]: a recipe is picked and edited, and its Start starts nothing and says [why]. */
    private fun assertOff(vm: MainViewModel, why: RecipesOff) {
        assertEquals(why, run(vm).off)
        assertEquals(why.line, line(vm))
        assertFalse(VmHarness.library(vm).recipeRouteReadyNow)
        assertFalse(run(vm).stopped, "nothing waits to be saved")

        val own = assertNotNull(vm.duplicateBrewRecipe(VmHarness.ownState(vm).builtinRecipes.first().id)).id
        VmHarness.idle()
        vm.pickRecipe(own)
        VmHarness.idle()
        assertEquals(own, VmHarness.ownState(vm).runnerRecipe()?.id, "picked, on the runner's page")

        vm.editRecipeDoc(RecipeDocOwner.BREW, own)
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.state.value, "it opens in the editor")
        assertNotNull(vm.saveRecipeDoc(), "and is saved")

        val said = VmHarness.ownState(vm).userMessages.size
        assertFalse(VmHarness.onMain("start") { vm.recipeRun.armAndStart(own) })
        VmHarness.idle()
        assertTrue(why.line in VmHarness.ownState(vm).userMessages.drop(said), "${VmHarness.ownState(vm).userMessages}")
        assertNull(run(vm).view)
        // The guided brew isn't there in its place.
        vm.brewSessionArm(VmHarness.ownState(vm).builtinRecipes.first(), startOnPour = false)
        VmHarness.idle()
        assertEquals("idle", VmHarness.ownState(vm).guidedBrew.phase)
        // Back to espresso, for a shot.
        val profile = VmHarness.ownState(vm).profiles.first().id
        vm.pickProfile(profile)
        VmHarness.idle()
        assertNull(VmHarness.ownState(vm).runnerRecipe())
        assertEquals(profile, VmHarness.ownState(vm).activeProfileId)
    }

    @Test fun `off while Crema can't tell which history file is right`() = assertOff(closed(), RecipesOff.HistoryClosed)

    @Test fun `off while the history is lost`() {
        val vm = startAfter { for (end in listOf("", "-wal", "-shm")) File(database.path + end).delete() }
        assertEquals(HistoryHealth.LOST, VmHarness.library(vm).historyHealthForTest)
        assertOff(vm, RecipesOff.HistoryClosed)
    }

    @Test fun `off while the history hasn't moved to the new database`() {
        HistoryStore.stage2Enabled = false
        assertOff(start(), RecipesOff.NotUpgraded)
    }

    @Test fun `off with a newer version's history, whether it opens to read or not`() {
        assertOff(startAfter { setMeta("min_writer_v") }, RecipesOff.TooNew)
        VmHarness.end(store)
        store = ViewModelStore()
        setMeta("min_reader_v")
        assertOff(start(), RecipesOff.TooNew)
    }

    @Test fun `once the history opens again, it says to restart, and the next start runs recipes`() {
        var saved = ByteArray(0)
        val vm = startAfter { saved = marker.readBytes(); assertTrue(marker.delete() && marker.mkdirs()) }
        assertTrue(marker.delete())
        marker.writeBytes(saved)
        VmHarness.onMain("try again") { VmHarness.library(vm).retryHistory() }
        VmHarness.idleUntil("open") { VmHarness.ownState(vm).historyHealth == HistoryHealth.OK }
        assertEquals("Your shot history is open again. Restart Crema to run recipes.", line(vm))
        VmHarness.end(store)
        store = ViewModelStore()
        val next = start()
        assertNull(line(next))
        assertTrue(VmHarness.library(next).recipeRouteReadyNow)
    }

    // ── Brew ─────────────────────────────────────────────────────────────

    private fun startIsOff(brew: @androidx.compose.runtime.Composable (MainViewModel) -> Unit) {
        val vm = closed()
        vm.pickRecipe(VmHarness.ownState(vm).builtinRecipes.first().id)
        VmHarness.idle()
        compose.setContent { CremaTheme { brew(vm) } }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-run-ready").assertExists()
        compose.onNodeWithTag("recipes-off").assertTextContains(RecipesOff.HistoryClosed.line)
        compose.onNodeWithTag("recipe-main").assertIsNotEnabled()
        // During a shot from the group head, Stop takes Start's place.
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL))
        VmHarness.idleUntil("the shot") { VmHarness.ownState(vm).machineStateName == MachineState.Espresso }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-stop").assertExists()
    }

    @Test
    @Config(qualifiers = "w1280dp-h800dp-land")
    fun `the tablet shows the recipe, the reason and Start off`() = startIsOff { BrewScreen(it, onNav = {}, onConnect = {}) }

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone shows the recipe, the reason and Start off`() = startIsOff { PhoneBrewScreen(it, onNav = {}, onConnect = {}) }
}
