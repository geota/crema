package coffee.crema.ui

import android.app.Application
import androidx.compose.material3.Surface
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.lifecycle.ViewModelStore
import coffee.crema.history.HistoryStore
import coffee.crema.history.ShotSaveResult
import coffee.crema.history.StoredShot
import coffee.crema.ui.components.SHOT_DOSE_STEPPER_TAG
import coffee.crema.ui.components.SHOT_SAVE_TAG
import coffee.crema.ui.components.SHOT_TDS_LINE_TAG
import coffee.crema.ui.components.SHOT_TDS_TAG
import coffee.crema.ui.phone.PhoneHistoryScreen
import coffee.crema.ui.screens.HistoryScreen
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** A shot's TDS and the extraction it gives (#767), through the real view model, both details and the core. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ShotTdsTest {
    @get:Rule val compose = createComposeRule()

    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private val shot = StoredShot(
        id = "s",
        completedAtMs = 1_700_000_000_000,
        durationMs = 28_000,
        doseG = 18f,
        yieldG = 38.2f,
        doseSource = "profile",
        visualizerId = "viz-s",
    )
    private val measured = shot.copy(tds = 9.35f, extractionYield = 19.84f)

    private fun vmWith(shot: StoredShot): MainViewModel {
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(listOf(shot)) }
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun MainViewModel.row() = VmHarness.rows(this).single { it.id == "s" }

    private fun MainViewModel.type(tds: String) = editShot("s") { it.copy(tds = tds) }

    private fun MainViewModel.save() = VmHarness.onMain("the save") { saveShotEditsNow("s") }

    private fun MainViewModel.reading() = row().let { it.tds to it.extractionYield }

    @Test
    fun `a typed TDS saves both, a cleared one removes both, one PATCH each`() {
        val vm = vmWith(shot)
        vm.type("9,35")
        assertEquals(ShotSaveResult.Saved, vm.save())
        assertEquals(9.35f to 19.84f, vm.reading())
        assertEquals(1, vm.shotEditCounts.patches)
        assertEquals(1, vm.shotEditCounts.decentResends)
        vm.type("")
        vm.save()
        assertEquals(null to null, vm.reading())
        assertEquals(2, vm.shotEditCounts.patches)
    }

    @Test
    fun `a dose edit works the extraction out again, another edit keeps an imported one`() {
        val vm = vmWith(measured.copy(extractionYield = 20.5f))
        vm.editShot("s") { it.copy(rating = 4) }
        vm.save()
        assertEquals(9.35f to 20.5f, vm.reading())
        vm.editShotDose(vm.row(), 18.5f)
        vm.save()
        assertEquals(9.35f to 19.31f, vm.reading())
    }

    @Test
    fun `a refused TDS stays unsaved, and typing the stored one back is no edit`() {
        val vm = vmWith(measured)
        vm.type("93.5")
        assertTrue(vm.shotEdits.unsaved(vm.row()))
        assertFalse(vm.shotEdits.saveable(vm.row()))
        assertEquals(ShotSaveResult.Refused, vm.save())
        assertEquals(9.35f to 19.84f, vm.reading())
        vm.type("9.35")
        assertNull(vm.shotEdits.draftFor("s")?.tds)
        assertFalse(vm.shotEdits.unsaved(vm.row()))
    }

    @Test
    fun `a TDS changed elsewhere since is a conflict`() {
        val vm = vmWith(measured)
        vm.type("9.5")
        assertEquals(listOf("TDS"), vm.shotEdits.draftFor("s")!!.conflicts(vm.row().copy(tds = 8f)))
    }

    private fun detail(vm: MainViewModel, phone: Boolean) {
        VmHarness.onMain("open") { vm.openShotInHistory("s") }
        compose.setContent {
            CompositionLocalProvider(LocalListMemory provides remember { ListMemory() }) {
                CremaTheme(darkTheme = true, forceDark = true) {
                    Surface { if (phone) PhoneHistoryScreen(vm, {}, {}) else HistoryScreen(vm, {}, {}) }
                }
            }
        }
        compose.waitUntil(10_000) {
            VmHarness.idle()
            compose.onAllNodes(hasTestTag(SHOT_TDS_TAG)).fetchSemanticsNodes().isNotEmpty()
        }
    }

    private fun typesAndSays(phone: Boolean) {
        val vm = vmWith(shot.copy(doseG = null, doseSource = null))
        detail(vm, phone)
        // No dose shows none, not 18.0 g.
        assertEquals(0, compose.onAllNodes(hasText("18.0")).fetchSemanticsNodes().size)
        compose.onNodeWithTag(SHOT_DOSE_STEPPER_TAG).performScrollTo()
        compose.onNodeWithTag(SHOT_TDS_LINE_TAG).assertDoesNotExist()
        val field = compose.onNodeWithTag(SHOT_TDS_TAG)
        field.performScrollTo().performTextReplacement("9,35")
        compose.onNodeWithTag(SHOT_TDS_LINE_TAG).assertTextEquals("Set the dose to see extraction.")
        compose.onNodeWithTag(SHOT_SAVE_TAG).assertIsEnabled()
        field.performTextReplacement("93.5")
        compose.onNodeWithTag(SHOT_TDS_LINE_TAG).assertTextEquals("TDS goes from 0 to 35%.")
        compose.onNodeWithTag(SHOT_SAVE_TAG).assertIsNotEnabled()
        field.performTextReplacement("0.94")
        compose.runOnIdle { vm.editShotDose(vm.row(), 18f) }
        compose.onNodeWithText("2.0% extracted").assertExists()
        compose.onNodeWithTag(SHOT_TDS_LINE_TAG).assertTextContains("Very little for a shot.", substring = true)
        compose.onNodeWithTag(SHOT_SAVE_TAG).assertIsEnabled()
    }

    @Test @Config(qualifiers = "w411dp-h891dp-xhdpi") fun `the phone's field`() = typesAndSays(phone = true)

    @Test @Config(qualifiers = "w1280dp-h800dp-land-hdpi") fun `the tablet's field`() = typesAndSays(phone = false)
}
