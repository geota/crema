package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.core.NotificationSource
import coffee.crema.core.SteamStopBy
import coffee.crema.ui.components.CalibrateSteamSheet
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlinx.coroutines.runBlocking
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

/**
 * The calibration sheet's Steam / Stop button (X55), through the view model
 * and the real host core: only where the app is known to start and stop the
 * DE1, and the same requests as Brew's Steam chip.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class SteamSheetButtonTest {
    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()
    private var clock = 0uL

    @After fun tearDown() = VmHarness.end(store)

    private fun settle(vm: MainViewModel) {
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        compose.waitForIdle()
    }

    private fun feed(vm: MainViewModel, source: NotificationSource, data: ByteArray) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, data, clock))
        settle(vm)
    }

    private fun state(vm: MainViewModel, state: Int, sub: Int) = feed(vm, NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), sub.toByte()))

    private fun tick(vm: MainViewModel, seconds: Int) {
        clock += (seconds * 1_000).toULong()
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(clock))
        settle(vm)
    }

    /** An idle DE1 with this GhcInfo (null: not read), and the sheet open on it. */
    private fun open(ghc: Int?, link: De1BleManager.State = De1BleManager.State.READY): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
        clock = SystemClock.elapsedRealtime().toULong() + 1_000uL
        state(vm, IDLE, 0)
        ghc?.let { word ->
            feed(vm, NotificationSource.DE1_MMR_READ, ByteArray(20).also {
                it[1] = 0x80.toByte(); it[2] = 0x38; it[3] = 0x1C
                it[4] = word.toByte()
            })
        }
        vm.steamMilk.openCalibration()
        compose.setContent {
            val ui by vm.ui.collectAsState()
            CremaTheme { CalibrateSteamSheet(ui.copy(bleState = link), vm, wide = true) }
        }
        settle(vm)
        return vm
    }

    private val button get() = compose.onNodeWithTag("calibrate-steam-button")

    @Test
    fun `Steam asks the DE1 to steam, Stop ends it, and Purge shows while the wand puffs`() {
        val vm = open(ghc = 0)
        button.assertTextEquals("Steam").assertIsEnabled().performScrollTo().performClick()
        settle(vm)
        // The core watches a request that went out: one not begun in 5 s offers Try again.
        assertNull(vm.ui.value.flowRetryOffer)
        tick(vm, 6)
        assertNotNull(vm.ui.value.flowRetryOffer, "Steam was asked for")

        state(vm, STEAM, 7)
        button.assertTextEquals("Stop").assertIsEnabled()
        tick(vm, 20)
        // The app's own tick, for the wall clock that stamps the stop.
        runBlocking { vm.coreTick() }
        button.performClick()
        settle(vm)
        state(vm, STEAM, PUFFING)
        button.assertTextEquals("Purge").assertIsEnabled().performClick()
        settle(vm)
        state(vm, IDLE, 0)
        button.assertTextEquals("Steam")
        assertEquals(SteamStopBy.App, assertNotNull(vm.ui.value.steamMilk.lastStop).by, "Stop was the app's")
        assertEquals(20f, vm.ui.value.steamMilk.draft?.timeSteamedS)
    }

    @Test
    fun `at a group head there is no button, at rest or steaming`() = noButton(ghc = 3)

    @Test
    fun `before the GhcInfo read there is no button`() = noButton(ghc = null)

    private fun noButton(ghc: Int?) {
        val vm = open(ghc)
        button.assertDoesNotExist()
        state(vm, STEAM, 7)
        assertNotNull(vm.ui.value.steamRun(), "steaming")
        button.assertDoesNotExist()
        state(vm, STEAM, PUFFING)
        button.assertDoesNotExist()
    }

    @Test
    fun `with no DE1 connected Steam is disabled, as Brew's chip is`() {
        open(ghc = 0, link = De1BleManager.State.DISCONNECTED)
        button.assertTextEquals("Steam").assertIsNotEnabled()
    }

    private companion object { const val IDLE = 2; const val STEAM = 5; const val PUFFING = 20 }
}
