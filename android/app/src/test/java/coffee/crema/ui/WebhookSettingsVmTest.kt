package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** #661: the Webhooks settings on a device on its own (it holds the DE1, so it sends). */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class WebhookSettingsVmTest {
    private val store = ViewModelStore()

    @After fun clear() {
        VmHarness.end(store)
    }

    @Test
    fun theSettersSaveAndThisDeviceSends() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        assertTrue(vm.webhooksSendHere())
        val before = vm.ui.value.webhooks
        assertFalse(before.enabled)
        assertTrue(before.events.shotCompleted && before.events.machineError)
        assertFalse(before.events.scaleConnected)

        vm.setWebhookEnabled(true)
        vm.setWebhookUrl("https://hooks.example/crema")
        vm.setWebhookEvent("scaleConnected", true)
        vm.setWebhookEvent("shotCompleted", false)
        vm.setWebhookEvent("nonsense", true)
        VmHarness.idle()

        val w = vm.ui.value.webhooks
        assertTrue(w.enabled)
        assertEquals("https://hooks.example/crema", w.url)
        assertTrue(w.events.scaleConnected)
        assertFalse(w.events.shotCompleted)
        // Shared: they travel in the common settings (and so in a backup).
        val common = vm.ui.value.commonSettings()
        assertEquals(true, common.webhookEnabled)
        assertEquals("https://hooks.example/crema", common.webhookUrl)
        assertEquals(w.events, common.webhookEvents)
    }

    @Test
    fun theUrlFieldShowsTheCoresReason() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        assertNull(vm.webhookUrlProblem(""))
        assertNull(vm.webhookUrlProblem("https://hooks.example/crema"))
        assertNotNull(vm.webhookUrlProblem("http://hooks.example/crema"))
        assertEquals("The URL can't carry a user name or password.", vm.webhookUrlProblem("https://me@hooks.example/"))
    }
}
