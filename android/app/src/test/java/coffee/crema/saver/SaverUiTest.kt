package coffee.crema.saver

import android.app.Application
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import coffee.crema.ui.MainUiState
import coffee.crema.ui.VmHarness
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.SaverOverlay
import coffee.crema.ui.components.SaverSettingsRows
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import kotlin.test.assertEquals

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w390dp-h844dp-port")
class SaverUiTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    @After fun end() = scope.cancel()

    @Test fun `phone settings expose actual sources after selecting photos`() = assertSourceControls(CremaStepperStyle.BareCompact)

    @Test @Config(qualifiers = "w1280dp-h800dp-land")
    fun `tablet settings expose actual sources after selecting photos`() = assertSourceControls(CremaStepperStyle.Bare)

    private fun assertSourceControls(style: CremaStepperStyle) {
        val controller = SaverController(RuntimeEnvironment.getApplication(), scope) { error(it) }
        compose.setContent {
            CremaTheme { Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                SaverSettingsRows(controller, style)
            } }
        }
        VmHarness.idleUntil("saver loaded") { controller.state.value.ready && !controller.state.value.busy }
        compose.waitForIdle()
        compose.onNodeWithText("Photos").performClick()
        VmHarness.idleUntil("photos selected") { controller.state.value.prefs.background == SaverBackground.Photos && !controller.state.value.busy }
        compose.waitForIdle()
        compose.onNodeWithText("Choose folder").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Picked from this device").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Picked from Google Photos").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Every").performScrollTo().assertIsDisplayed()
    }

    @Test fun `overlay tap still dismisses and prior brightness is restored`() {
        val controller = SaverController(RuntimeEnvironment.getApplication(), scope) { error(it) }
        val visible = mutableStateOf(true)
        val clock = MutableStateFlow(SystemClock.elapsedRealtime())
        val window = compose.activity.window
        compose.runOnIdle { window.attributes = window.attributes.apply { screenBrightness = 0.42f } }
        compose.setContent { CremaTheme {
            if (visible.value) SaverOverlay(controller, MainUiState(), flowOf(null), clock, window) { visible.value = false }
        } }
        VmHarness.idleUntil("saver loaded") { controller.state.value.ready && !controller.state.value.busy }
        compose.waitForIdle()
        compose.runOnIdle { controller.update { it.copy(background = SaverBackground.Black, nightOn = false) } }
        VmHarness.idleUntil("black selected") { controller.state.value.prefs.background == SaverBackground.Black && !controller.state.value.busy }
        compose.waitForIdle()
        compose.waitUntil(5_000) { window.attributes.screenBrightness == 0.05f }
        compose.onNode(hasClickAction()).performClick()
        compose.waitForIdle()
        VmHarness.idleUntil("dismiss and restore brightness") { !visible.value && window.attributes.screenBrightness == 0.42f }
        assertEquals(0.42f, window.attributes.screenBrightness)
    }
}
