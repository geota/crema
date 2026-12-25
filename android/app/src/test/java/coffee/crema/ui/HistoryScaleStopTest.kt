package coffee.crema.ui

import android.app.Application
import androidx.compose.runtime.remember
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.assertTextEquals
import androidx.lifecycle.ViewModelStore
import coffee.crema.history.StoredShot
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertTrue

/**
 * History says a stored shot was stopped from the scale's button (#700), as
 * the live Last shot card does; any other stop says nothing.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class HistoryScaleStopTest {
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun shot(id: String, scale: Boolean) = StoredShot(
        id = id, completedAtMs = 1_700_000_000_000, durationMs = 28_000, yieldG = 36f, profileName = "Example profile",
        stopByScaleButton = scale,
    )

    private fun says(phone: Boolean) {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        runBlocking {
            assertTrue(VmHarness.library(vm).historyStoreForTest.save(listOf(shot("shot-scale", true), shot("shot-app", false))))
        }
        VmHarness.idleUntil("the shots") { vm.ui.value.history["shot-app"] != null }
        VmHarness.onMain("open it") { vm.openShotInHistory("shot-scale") }
        compose.setContent {
            androidx.compose.runtime.CompositionLocalProvider(LocalListMemory provides remember { ListMemory() }) {
                coffee.crema.ui.theme.CremaTheme {
                    if (phone) coffee.crema.ui.phone.PhoneHistoryScreen(vm, {}, {}) else coffee.crema.ui.screens.HistoryScreen(vm, {}, {})
                }
            }
        }
        compose.waitUntil(10_000) { VmHarness.idle(); compose.onAllNodesWithTag("scale-stop").fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithTag("scale-stop").assertTextEquals("Stopped with the scale button")
        VmHarness.onMain("open the other") { vm.openShotInHistory("shot-app") }
        compose.waitUntil(10_000) { VmHarness.idle(); compose.onAllNodesWithTag("scale-stop").fetchSemanticsNodes().isEmpty() }
        compose.onAllNodesWithTag("scale-stop").assertCountEquals(0)
    }

    @Test @Config(qualifiers = "w411dp-h1600dp-xhdpi") fun `on a phone`() = says(true)
    @Test @Config(qualifiers = "w1280dp-h800dp-land-mdpi") fun `on a tablet`() = says(false)
}
