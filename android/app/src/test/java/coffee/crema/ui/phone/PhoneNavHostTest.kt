package coffee.crema.ui.phone

import android.app.Application
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.lifecycle.ViewModelStore
import coffee.crema.ui.VmHarness
import coffee.crema.ui.components.rememberConfirmLeave
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w360dp-h800dp-port")
class PhoneNavHostTest {
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    @Test fun externalNavigationAsksBeforeLeavingAnOpenEditor() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        var request by mutableStateOf<String?>(null)
        compose.setContent {
            CremaTheme {
                PhoneNavHost(
                    vm = vm,
                    onConnect = {},
                    brewContent = { nav -> TextButton(onClick = { nav("bean-edit") }) { Text("Open editor") } },
                    scaleContent = {},
                    profilesContent = { _, _ -> },
                    beansContent = {},
                    historyContent = { Text("History destination") },
                    settingsContent = {},
                    profileEditContent = {},
                    beanEditContent = { onBack ->
                        rememberConfirmLeave(dirty = true, onLeave = onBack)
                        Text("Unsaved draft")
                    },
                    roasterEditContent = {},
                    logBrewContent = {},
                    recipeEditContent = {},
                    debugContent = {},
                    navRequest = request,
                    onNavRequestHandled = { request = null },
                )
            }
        }
        compose.onNodeWithText("Open editor").performClick()
        compose.onNodeWithText("Unsaved draft").assertExists()

        compose.runOnIdle { request = "history" }
        compose.onNodeWithText("Discard unsaved changes?").assertExists()
        compose.onNodeWithText("Keep editing").performClick()
        compose.onNodeWithText("Unsaved draft").assertExists()
        compose.onNodeWithText("History destination").assertDoesNotExist()

        compose.runOnIdle { request = "history" }
        compose.onNodeWithText("Discard unsaved changes?").assertExists()
        compose.onNodeWithText("Discard").performClick()
        compose.onNodeWithText("History destination").assertExists()
        compose.onNodeWithText("Unsaved draft").assertDoesNotExist()
    }
}
