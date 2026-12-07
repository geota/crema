package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.FlowCalMachine
import coffee.crema.settings.ConfigSnapshot
import coffee.crema.settings.ConfigSnapshotGoldenTest
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * #747: a remote shows the hub's learned weight estimate model, not its own
 * default. The hub's snapshot carries its model row; the remote's core takes
 * it (its estimate uses the hub's base) and its Settings row shows the hub's
 * words with the button off. An older hub sends none: the remote's row says
 * to change it on the hub, as before.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RemoteRetentionVmTest {
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
        return vm
    }

    private fun snapshot(rev: Long, withRetention: Boolean): String {
        val golden = coreJson.decodeFromString(
            ConfigSnapshot.serializer(),
            coffee.crema.ble.proxy.Golden.require("config-snapshot/schema.json"),
        )
        val cfg = golden.copy(rev = rev, retention = golden.retention.takeIf { withRetention })
        return coreJson.encodeToString(ConfigSnapshot.serializer(), cfg)
    }

    @Test
    fun `a hub's snapshot carries its model row`() {
        val vm = build()
        vm.flowCal.refresh()
        val sent = VmHarness.remoteConfig(vm).configSnapshotJson()
        val retention = assertNotNull(coreJson.parseToJsonElement(sent).jsonObject["retention"], sent)
        assertEquals(vm.flowCal.ui.value.retention, coreJson.decodeFromJsonElement(coffee.crema.core.RetentionView.serializer(), retention))
    }

    @Test
    fun `a remote shows the hub's model, and an older hub's leaves the hub note`() {
        val vm = build()
        VmHarness.bridge(vm).setReadOnly(true)
        val remote = VmHarness.remoteConfig(vm)
        remote.onRoleStarting("secondary", refind = false)
        VmHarness.idle()

        remote.applyRemoteConfig(snapshot(rev = 1, withRetention = true))
        VmHarness.idle()
        val shown = assertNotNull(vm.flowCal.ui.value.retention)
        val hub = ConfigSnapshotGoldenTest.HUB_RETENTION
        assertEquals(hub.row, shown.row)
        assertEquals(hub.baseInUseG, shown.baseInUseG)
        assertEquals(FlowCalMachine.Remote, shown.machine)
        assertEquals(false, shown.buttonEnabled, "a remote never changes the hub's model")

        remote.applyRemoteConfig(snapshot(rev = 2, withRetention = false))
        VmHarness.idle()
        val older = assertNotNull(vm.flowCal.ui.value.retention)
        assertTrue(older.row != hub.row, older.row)
        assertEquals(false, older.buttonEnabled)
    }
}
