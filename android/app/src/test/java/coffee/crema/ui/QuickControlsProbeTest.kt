package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.NotificationSource
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import kotlin.test.assertEquals
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Quick Controls' Steam stepper with a milk probe (#857): Stop at, and the time behind Change. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class QuickControlsProbeTest {
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun feed(vm: MainViewModel, source: NotificationSource, data: ByteArray, atMs: Int) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, data, atMs.toULong()))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun on(phone: Boolean) {
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0)
        VmHarness.bridge(vm).run { connectThermometer("AA:BB:CC:DD:EE:31", listOf("0001c155-5f7c-ce0b-3342-a58cf0def2d9")); thermometerSubscribed(0uL) }
        for (t in 100..900 step 200) feed(vm, NotificationSource.THERMOMETER_NOTIFY, byteArrayOf(500.toByte(), (500 shr 8).toByte()), t)
        vm.milkStop.allow(true)
        vm.setQcSteamTime(44f)
        compose.setContent {
            CremaTheme { if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {}) }
        }
        fun text(t: String): SemanticsNodeInteraction = compose.onNodeWithText(t)
        compose.onNode(if (phone) hasContentDescription("sliders-horizontal") else hasText("Quick Controls")).performClick()
        text("STOP AT").run { if (phone) performScrollTo(); assertIsDisplayed() }
        text("70").performClick()
        compose.waitForIdle()
        assertEquals(70f to 44f, vm.ui.value.run { milkStop.answer.atC to qcSteamTimeS }, "Stop at, not the time")
        text("Change").performClick()
        text("STOP AT").assertDoesNotExist()
        text("30").performClick()
        compose.waitForIdle()
        assertEquals(70f to 30f, vm.ui.value.run { milkStop.answer.atC to qcSteamTimeS }, "the time, not Stop at")
        text("Done").performClick()
        text("STOP AT").assertIsDisplayed()
        vm.milkStop.allow(false)
        compose.waitForIdle()
        text("STOP AT").assertDoesNotExist()
        text("The probe only shows the temperature. The timer stops steam.").assertIsDisplayed()
    }

    @Test @Config(qualifiers = "w1280dp-h800dp") fun `on a tablet`() = on(phone = false)
    @Test @Config(qualifiers = "w412dp-h892dp") fun `on a phone`() = on(phone = true)
}
