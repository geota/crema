package coffee.crema.ui

import android.app.Application
import android.content.ClipDescription
import android.content.ClipboardManager
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.test.core.app.ApplicationProvider
import coffee.crema.mqtt.MqttSetupStep
import coffee.crema.ui.components.HomeAutomationPage
import coffee.crema.ui.components.MqttSetupContent
import coffee.crema.ui.components.TAG_MQTT_COMMANDS
import coffee.crema.ui.components.TAG_MQTT_DISCOVERY
import coffee.crema.ui.components.TAG_MQTT_PASSWORD
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/** Settings › Sharing › Home automation (#827): off by default, and the setup sheet's sign-in step. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class HomeAutomationPageTest {
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun show(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        compose.setContent {
            CremaTheme {
                val ui by vm.ui.collectAsStateWithLifecycle()
                Column(Modifier.verticalScroll(rememberScrollState())) { HomeAutomationPage(vm, ui) { _, content -> Column { content() } } }
            }
        }
        compose.waitForIdle()
        return vm
    }

    @Test
    fun `it starts off, with nothing to connect to, and commands go on only by their switch`() {
        val vm = show()
        assertFalse(vm.mqtt.settings.value.enabled)
        compose.onNodeWithText("Set up").assertExists()
        compose.onNodeWithText("Broker").assertDoesNotExist()
        compose.onNodeWithTag(TAG_MQTT_DISCOVERY).assertIsOn()
        compose.onNodeWithTag(TAG_MQTT_COMMANDS).assertIsOff().performScrollTo().performClick()
        VmHarness.idleUntil("commands on") { vm.mqtt.settings.value.publish.commands }
        assertFalse(vm.mqtt.settings.value.enabled)
    }

    @Test
    fun `the last step never calls a switch that is on off`() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        vm.mqttSetup.open(MqttSetupStep.Connect)
        compose.setContent {
            CremaTheme {
                val state by vm.mqttSetup.state.collectAsStateWithLifecycle()
                val s by vm.mqtt.settings.collectAsStateWithLifecycle()
                state?.let { MqttSetupContent(vm, vm.mqttSetup, it, s) }
            }
        }
        compose.onNodeWithText("Off until you turn it on.").assertExists()
        compose.onNodeWithTag(TAG_MQTT_COMMANDS).performScrollTo().performClick()
        VmHarness.idleUntil("commands on") { vm.mqtt.settings.value.publish.commands }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_MQTT_COMMANDS).assertIsOn()
        compose.onNodeWithText("Off until you turn it on.").assertDoesNotExist()
    }

    @Test
    fun `the sign-in step shows the password Crema made, and Copy marks it sensitive`() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        vm.mqttSetup.open(MqttSetupStep.SignIn)
        VmHarness.idleUntil("a password") { vm.mqttSetup.state.value?.made != null }
        compose.setContent {
            CremaTheme {
                val state by vm.mqttSetup.state.collectAsStateWithLifecycle()
                val s by vm.mqtt.settings.collectAsStateWithLifecycle()
                state?.let { MqttSetupContent(vm, vm.mqttSetup, it, s) }
            }
        }
        val made = assertNotNull(vm.mqttSetup.state.value?.made)
        assertTrue(Regex("([a-z0-9]{4}-){4}[a-z0-9]{4}").matches(made))
        compose.onNodeWithTag(TAG_MQTT_PASSWORD).assertTextContains("crema · $made")
        compose.onNodeWithText("Copy").performClick()
        val clipboard = ApplicationProvider.getApplicationContext<Application>().getSystemService(ClipboardManager::class.java)
        val clip = assertNotNull(clipboard.primaryClip)
        assertEquals(made, clip.getItemAt(0).text.toString())
        assertTrue(clip.description.extras.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE))
        // Nothing of the sheet is in force.
        assertFalse(vm.mqtt.settings.value.enabled)
    }
}
