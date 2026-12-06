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

/**
 * #661: a restore never applies a backup's webhook settings on its own (a
 * backup can come from someone else). This device keeps its values, and the
 * user is asked, with the host the URL sends to; declining keeps this
 * device's values. The rule is the core's `webhook_restore_hold`.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RestoreWebhookHoldTest {
    private val store = ViewModelStore()

    @After fun clear() {
        VmHarness.end(store)
    }

    private fun bundle(common: String) = listOf(
        """{"kind":"crema-backup/v1","createdAt":1,"beanCount":0}""",
        """{"kind":"settings","_shell":"web","common":$common}""",
    ).joinToString("\n")

    private fun started(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun restore(vm: MainViewModel, common: String) {
        val before = vm.ui.value.userMessages.count { it.startsWith("Restored ") }
        vm.restoreBackupFromText(bundle(common), MainViewModel.RestoreMode.WIPE)
        VmHarness.idleUntil("the restore") { vm.ui.value.userMessages.count { it.startsWith("Restored ") } > before }
        VmHarness.idle()
    }

    @Test
    fun onInTheBackupOffHereIsHeldWithItsHostAndAppliedOnlyOnOk() {
        val vm = started()
        assertFalse(vm.ui.value.webhooks.enabled)

        restore(vm, """{"maxShotDurationS":45,"webhookEnabled":true,"webhookUrl":"https://Hooks.Example.com:8443/in"}""")

        val s = vm.ui.value
        // The rest of the settings restored; the webhook didn't.
        assertEquals(45f, s.maxShotDurationS)
        assertFalse(s.webhooks.enabled)
        assertEquals("", s.webhooks.url)
        val held = assertNotNull(vm.restoreWebhookHold.value)
        assertTrue(held.enabled)
        assertEquals("hooks.example.com:8443", held.host)
        val body = heldWebhookMessage(held, s.webhooks)
        assertEquals("    hooks.example.com:8443", body.lines()[2])
        assertTrue("Full address: https://hooks.example.com:8443/in" in body, body)

        vm.applyRestoreWebhook()
        VmHarness.idle()
        assertTrue(vm.ui.value.webhooks.enabled)
        assertEquals("https://hooks.example.com:8443/in", vm.ui.value.webhooks.url)
        assertNull(vm.restoreWebhookHold.value)
    }

    @Test
    fun decliningKeepsThisDevicesValues() {
        val vm = started()
        restore(vm, """{"webhookEnabled":true,"webhookUrl":"https://mine.example/h","webhookEvents":{"scaleConnected":true}}""")
        vm.applyRestoreWebhook()
        VmHarness.idle()

        // Switched off in the backup, with another URL: asked, and declined.
        restore(vm, """{"webhookEnabled":false,"webhookUrl":"https://other.example/x"}""")
        assertNotNull(vm.restoreWebhookHold.value)
        vm.keepRestoreWebhook()
        VmHarness.idle()

        val s = vm.ui.value
        assertNull(vm.restoreWebhookHold.value)
        assertTrue(s.webhooks.enabled)
        assertEquals("https://mine.example/h", s.webhooks.url)
        assertTrue(s.webhooks.events.scaleConnected)
    }

    @Test
    fun aBackupWithoutTheFieldsOrWithARefusedUrlOffersNothingAndKeepsThisDevices() {
        val vm = started()
        restore(vm, """{"webhookEnabled":true,"webhookUrl":"https://mine.example/h"}""")
        vm.applyRestoreWebhook()
        VmHarness.idle()

        // An older backup: no webhook fields at all.
        restore(vm, """{"maxShotDurationS":40}""")
        assertNull(vm.restoreWebhookHold.value)
        assertTrue(vm.ui.value.webhooks.enabled)
        assertEquals("https://mine.example/h", vm.ui.value.webhooks.url)

        // A URL the rule refuses: nothing offered, not even its switch.
        restore(vm, """{"webhookEnabled":false,"webhookUrl":"http://evil.example/x"}""")
        assertNull(vm.restoreWebhookHold.value)
        assertTrue(vm.ui.value.webhooks.enabled)
        assertEquals("https://mine.example/h", vm.ui.value.webhooks.url)
    }

    @Test
    fun aPre661WebBackupsPlatformWebhooksAreOfferedToo() {
        val vm = started()
        val before = vm.ui.value.userMessages.count { it.startsWith("Restored ") }
        val bundle = listOf(
            """{"kind":"crema-backup/v1","createdAt":1,"beanCount":0}""",
            """{"kind":"settings","_shell":"web","common":{"maxShotDurationS":45},"webhookEnabled":true,"webhookUrl":"https://old.example/h"}""",
        ).joinToString("\n")
        vm.restoreBackupFromText(bundle, MainViewModel.RestoreMode.WIPE)
        VmHarness.idleUntil("the restore") { vm.ui.value.userMessages.count { it.startsWith("Restored ") } > before }
        VmHarness.idle()
        assertFalse(vm.ui.value.webhooks.enabled)
        val held = assertNotNull(vm.restoreWebhookHold.value)
        assertTrue(held.enabled)
        assertEquals("old.example", held.host)
    }
}
