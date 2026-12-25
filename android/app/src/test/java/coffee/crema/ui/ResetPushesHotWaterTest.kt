package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.HotWaterMode
import coffee.crema.core.HotWaterTarget
import coffee.crema.core.NotificationSource
import coffee.crema.settings.AppPrefs
import coffee.crema.ui.RemoteFixture.Companion.savedPrefs
import coffee.crema.ui.RemoteFixture.Companion.writePrefs
import java.io.File
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals

/**
 * Restore defaults and Erase all data reset the hot-water dose to ratio 1:3
 * and push it (hot-water modes spec §4 writers, AC-HW25): the core's target
 * and the packet it writes follow at once, not at the next connect.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ResetPushesHotWaterTest {

    private val store = ViewModelStore()

    @After
    fun tearDown() {
        VmHarness.end(store)
    }

    /** The machine's packet: water 90 °C / 200 ml / 45 s (see SteamHotWaterTargetsTest). */
    private val machinePacket = byteArrayOf(0x40, 160.toByte(), 30, 90, 200.toByte(), 45, 220.toByte(), 88, 128.toByte())

    private fun volume200(): MainViewModel {
        writePrefs(AppPrefs(idleSleepMin = 30, qcHotWaterMode = HotWaterMode.Volume, qcHotWaterVolumeMl = 210f, qcHotWaterTimeS = 40f, qcHotWaterTimeNoLimit = false, qcHotWaterRatio = 2f))
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_SHOT_SETTINGS, machinePacket, 0uL)
        assertEquals(HotWaterMode.Volume, coreTarget(vm).mode)
        return vm
    }

    /** The core's target once the lane made the calls queued before (#1256). */
    private fun coreTarget(vm: MainViewModel) = VmHarness.drainCoreLane(vm).let {
        coreJson.decodeFromString(HotWaterTarget.serializer(), VmHarness.bridge(vm).hotWaterTargetJson())
    }

    private fun assertResetAndPushed(vm: MainViewModel, what: String, saved: () -> Boolean = ::savedRatio) {
        assertEquals(HotWaterUi.defaults, VmHarness.ownState(vm).hotWaterDose(), "$what: ratio 1:3")
        assertEquals(HotWaterMode.Ratio, coreTarget(vm).mode, "$what: pushed to the core")
        // Outputs from before the reset may still be queued, and each shows its
        // own target for a moment. The core's follows the profile meanwhile.
        VmHarness.idleUntil("$what: the readout's target") { vm.ui.value.hotWaterTarget == coreTarget(vm) }
        VmHarness.idleUntil("$what: the packet") { vm.ui.value.de1ShotSettings?.hot_water_volume == coreTarget(vm).wireVolumeMl }
        VmHarness.idleUntil("$what: saved", done = saved)
    }

    private fun savedRatio() = runCatching { savedPrefs().qcHotWaterMode }.getOrNull() == HotWaterMode.Ratio

    /** Erase deletes prefs.json, which may land after the reset's save. */
    private fun prefsGone() = !File(VmHarness.app().filesDir, "prefs.json").exists()

    @Test
    fun `restore defaults resets the dose and pushes it`() {
        val vm = volume200()
        vm.resetPreferences()
        VmHarness.idle()
        assertResetAndPushed(vm, "reset")
    }

    @Test
    fun `erase all data resets the dose and pushes it`() {
        val vm = volume200()
        val erased = vm.eraseAll()
        try {
            VmHarness.idle()
            assertResetAndPushed(vm, "erase") { prefsGone() || savedRatio() }
        } finally {
            // The reset packet and prefs observation can both happen before
            // the non-cancellable disk erase releases the process-wide lock.
            VmHarness.awaitJob("the erase finished", erased)
        }
    }
}
