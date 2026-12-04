package coffee.crema.ui.components

import android.app.Application
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import coffee.crema.core.FlowCalMachine
import coffee.crema.core.RetentionFit
import coffee.crema.core.RetentionView
import coffee.crema.history.StoredShot
import coffee.crema.history.estimateModelLine
import coffee.crema.ui.theme.CremaTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNull

/**
 * The "Weight estimate model" row (#675, §9.6.8) on Android: each state shows
 * the core's words and button, dimmed where it can't act, and the button runs
 * Use defaults or, after it, Learn again. Shot detail's provenance line too.
 * The web's `BrewDefaultsSection.vitest.ts` checks the same.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RetentionRowTest {
    @get:Rule val compose = createComposeRule()

    private val calls = mutableListOf<String>()

    private fun view(row: String, button: String = "Use defaults", useDefaults: Boolean = false, enabled: Boolean = true) =
        RetentionView(
            machine = if (enabled) FlowCalMachine.Ready else FlowCalMachine.Remote,
            useDefaults = useDefaults,
            fit = RetentionFit(baseG = 6f, shots = 0u, adopted = false),
            baseInUseG = 6f,
            row = row,
            button = button,
            buttonEnabled = enabled,
            useDefaultsToast = "The weight estimate uses standard values again.",
        )

    private fun show(v: RetentionView?) {
        compose.setContent {
            CremaTheme {
                RetentionRow(v, onUseDefaults = { calls += "useDefaults" }, onLearnAgain = { calls += "learnAgain" })
            }
        }
    }

    @Test
    fun fewerThan8Shots() {
        show(view("Using standard values. Weigh 8 or more shots with a scale to learn this machine's."))
        compose.onNodeWithText("Weight estimate model").assertExists()
        compose.onNodeWithText("Using standard values. Weigh 8 or more shots with a scale to learn this machine's.").assertExists()
        compose.onNodeWithTag("retention-button", useUnmergedTree = true).assertIsEnabled().performClick()
        assertEquals(listOf("useDefaults"), calls)
    }

    @Test
    fun learned() {
        show(view("Learned from 12 weighed shots: the puck and group hold 0.95 g per g of dose + 9.1 g."))
        compose.onNodeWithText("Learned from 12 weighed shots: the puck and group hold 0.95 g per g of dose + 9.1 g.").assertExists()
    }

    @Test
    fun notAdopted() {
        show(view("Standard values are still more accurate on your shots."))
        compose.onNodeWithText("Standard values are still more accurate on your shots.").assertExists()
    }

    @Test
    fun afterUseDefaultsTheButtonLearnsAgain() {
        show(view("Using standard values: the puck and group hold 0.95 g per g of dose + 6 g.", "Learn again", useDefaults = true))
        compose.onNodeWithText("Learn again").assertExists()
        compose.onNodeWithTag("retention-button", useUnmergedTree = true).performClick()
        assertEquals(listOf("learnAgain"), calls)
    }

    @Test
    fun aRemoteDimsTheButton() {
        show(view("Change on the hub.", enabled = false))
        compose.onNodeWithText("Change on the hub.").assertExists()
        compose.onNodeWithTag("retention-button", useUnmergedTree = true).assertIsNotEnabled()
    }

    @Test
    fun nothingBeforeTheCoreHasAView() {
        show(null)
        compose.onNodeWithText("Weight estimate model").assertDoesNotExist()
    }

    @Test
    fun theShotLineNamesTheWeighedShots() {
        val shot = StoredShot(id = "s", completedAtMs = 1, durationMs = 30_000, estimatedYieldG = 35.2f, estimateModelShots = 12)
        assertEquals("≈ 35.2 g est. · learned from 12 weighed shots", shot.estimateModelLine("g", " · learned from 12 weighed shots"))
        assertNull(shot.estimateModelLine("g", ""), "no line with the standard values")
        assertNull(shot.copy(yieldG = 36f).estimateModelLine("g", " · learned from 12 weighed shots"), "a weighed shot")
    }
}
