package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.SettingWriteOrder
import coffee.crema.ble.profileWriteAckSource
import coffee.crema.core.NotificationSource
import coffee.crema.core.WriteTarget
import coffee.crema.persist.SafeFile
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * Brew's Steam, Hot water and Flush buttons (X60), both layouts, over a real
 * VM and the real core: a tap does what the button showed when it was
 * touched, a start does nothing for a second after a run ends, and a Stop
 * always goes at once.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class BrewModeButtonsTest {
    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()
    private lateinit var vm: MainViewModel

    /** The machine states the app asked the DE1 for, by their wire number. */
    private val asked = CopyOnWriteArrayList<Int>()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun tearDown() = VmHarness.end(store)

    private fun now() = SystemClock.elapsedRealtime().toULong()

    /** The screen is up. Before that `compose.waitForIdle()` has nothing to wait for, and takes two real seconds to say so (#881). */
    private var shown = false

    private fun settle() {
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        if (shown) compose.waitForIdle()
    }

    private fun de1(state: Int, sub: Int) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), sub.toByte()), now()))
        settle()
    }

    private fun mmr(register: Int, value: Int) {
        val bytes = ByteArray(20).also {
            it[0] = 4
            it[1] = 0x80.toByte(); it[2] = (register shr 8).toByte(); it[3] = register.toByte()
            for (i in 0..3) it[4 + i] = (value shr (8 * i)).toByte()
        }
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_MMR_READ, bytes, now()))
        settle()
    }

    /** Brew on an idle DE1 that the app may start and stop, no recipe on it. */
    private fun brew(phone: Boolean) {
        vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
        val write: suspend (WriteTarget, ByteArray, Boolean, () -> UInt?, (() -> Boolean)?, SettingWriteOrder.Place?) -> Boolean =
            { target, data, _, ack, _, _ ->
                // A profile's writes are acknowledged, as the radio does: a start waits for the profile.
                val source = profileWriteAckSource(target)
                val upload = ack()
                if (source != null && upload != null) VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onProfileWriteAck(source, data, now(), upload))
                if (target == WriteTarget.De1RequestedState) asked += data[0].toInt()
                true
            }
        CoreLane::class.java.getDeclaredField("writeDe1").apply { isAccessible = true }.set(VmHarness.coreLane(vm), write)
        de1(IDLE, 0)
        // The machine's model and settings, as the connect sweep reads them.
        mmr(0x000C, 1)
        mmr(0x381C, 0)
        mmr(0x3830, 4242)
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_SHOT_SETTINGS, byteArrayOf(0, 148.toByte(), 60, 80, 108, 60, 36, 92, 0), now()))
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).connectSweep("{}", now()))
        settle()
        compose.setContent { CremaTheme { if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {}) } }
        shown = true
        val ble = MainViewModel::class.java.getDeclaredField("ble").apply { isAccessible = true }.get(vm)
        @Suppress("UNCHECKED_CAST")
        (De1BleManager::class.java.getDeclaredField("_state").apply { isAccessible = true }.get(ble) as MutableStateFlow<De1BleManager.State>)
            .value = De1BleManager.State.READY
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore)
            .update { it.copy(bleState = De1BleManager.State.READY) }
        settle()
        // A run, ended long enough ago that it holds nothing back.
        de1(HOT_WATER, 0)
        de1(IDLE, 0)
        VmHarness.advance(2_000)
        settle()
        asked.clear()
    }

    private fun chip(tag: String) = compose.onNodeWithTag(tag)

    private fun aPressBegunOnStopStops(phone: Boolean) {
        brew(phone)
        de1(STEAM, 0)
        // Held down on Stop while the steam ends: the release is that Stop, not a new steam.
        chip("brew-steam").performTouchInput { down(center) }
        de1(IDLE, 0)
        chip("brew-steam").performTouchInput { up() }
        settle()
        assertEquals(listOf(IDLE), asked, "only the Stop it showed")
    }

    @Test
    fun `on the tablet a press begun on Stop stops, though the run ended under the finger`() = aPressBegunOnStopStops(phone = false)

    @Test
    fun `on the phone a press begun on Stop stops, though the run ended under the finger`() = aPressBegunOnStopStops(phone = true)

    private fun aStartWaitsASecond(phone: Boolean) {
        brew(phone)
        de1(STEAM, 0)
        de1(IDLE, 0)
        chip("brew-water").performClick()
        chip("brew-flush").performClick()
        chip("brew-steam").performClick()
        settle()
        assertTrue(asked.isEmpty(), "nothing starts within a second of a run: $asked")
        VmHarness.advance(1_000)
        settle()
        chip("brew-water").performClick()
        VmHarness.idleUntil("hot water asked for") { HOT_WATER in asked }
        assertEquals(listOf(HOT_WATER), asked)
    }

    @Test
    fun `on the tablet a start does nothing for a second after a run ends`() = aStartWaitsASecond(phone = false)

    @Test
    fun `on the phone a start does nothing for a second after a run ends`() = aStartWaitsASecond(phone = true)

    /** A menu or a sheet over Brew closes under a double tap: its second tap starts nothing, and a Stop still goes. */
    private fun aStartWaitsForASheet(phone: Boolean) {
        brew(phone)
        VmHarness.onMain("a sheet closed") { vm.pressGuard.uncovered() }
        listOf("brew-water", "brew-flush", "brew-steam", "brew-coffee").forEach { chip(it).performClick() }
        settle()
        assertTrue(asked.isEmpty(), "it was for the sheet: $asked")
        VmHarness.advance(1_100)
        settle()
        chip("brew-water").performClick()
        VmHarness.idleUntil("hot water asked for") { HOT_WATER in asked }
        de1(HOT_WATER, 0)
        asked.clear()
        VmHarness.onMain("a sheet closed") { vm.pressGuard.uncovered() }
        chip("brew-water").performClick()
        VmHarness.idleUntil("its Stop") { IDLE in asked }
    }

    @Test
    fun `on the tablet a tap meant for a sheet starts nothing, and Stop goes`() = aStartWaitsForASheet(phone = false)

    @Test
    fun `on the phone a tap meant for a sheet starts nothing, and Stop goes`() = aStartWaitsForASheet(phone = true)

    @Test
    fun `a Stop goes at once, even right after a run, and Flush stops a flush`() {
        brew(phone = false)
        de1(STEAM, 0)
        de1(IDLE, 0)
        // A flush begun at the group head straight after.
        de1(FLUSH, 0)
        chip("brew-flush").performClick()
        settle()
        assertEquals(listOf(IDLE), asked)
    }

    @Test
    fun `a press begun on a start starts, though a run began under the finger`() {
        brew(phone = false)
        chip("brew-steam").performTouchInput { down(center) }
        de1(HOT_WATER, 0)
        chip("brew-steam").performTouchInput { up() }
        // The Steam it showed, not a Stop: sent, or held while a profile loads (the core's
        // timing). The core's start goes through Idle from the flow that ran, as any Steam tap does.
        val steamHeld = { VmHarness.log(vm).any { it.endsWith("Steam request held until the profile finishes loading") } }
        VmHarness.idleUntil("steam asked for") { STEAM in asked || steamHeld() }
        settle()
        assertTrue(STEAM in asked || steamHeld(), "the Steam it showed: $asked")
        if (STEAM !in asked) assertTrue(asked.isEmpty(), "no Stop on its own: $asked")
    }

    /** An accessibility or keyboard click: no press of its own. */
    private fun accessibilityClick(tag: String) {
        chip(tag).performSemanticsAction(SemanticsActions.OnClick)
        settle()
    }

    private fun aCancelledPressLeavesNothing(phone: Boolean) {
        brew(phone)
        // A press begun on Start, dragged off and released: no click.
        chip("brew-steam").performTouchInput {
            down(center)
            moveBy(androidx.compose.ui.geometry.Offset(0f, height * 4f))
            up()
        }
        settle()
        assertTrue(asked.isEmpty(), "a cancelled press does nothing: $asked")
        // Steam started at the group head; the chip's Stop, by accessibility.
        de1(STEAM, 0)
        accessibilityClick("brew-steam")
        assertEquals(listOf(IDLE), asked, "the Stop it shows now, not the cancelled press's Start")
    }

    @Test
    fun `on the tablet a cancelled press leaves nothing, so a later accessibility Stop stops`() = aCancelledPressLeavesNothing(phone = false)

    @Test
    fun `on the phone a cancelled press leaves nothing, so a later accessibility Stop stops`() = aCancelledPressLeavesNothing(phone = true)

    private fun aFinishedPressLeavesNothing(phone: Boolean) {
        brew(phone)
        de1(STEAM, 0)
        de1(IDLE, 0)
        // A press on Start inside the second's hold: it ends, and does nothing.
        chip("brew-steam").performClick()
        settle()
        assertTrue(asked.isEmpty(), "held: $asked")
        de1(STEAM, 0)
        accessibilityClick("brew-steam")
        assertEquals(listOf(IDLE), asked, "the Stop it shows now, not the last press's Start")
    }

    @Test
    fun `on the tablet a finished press leaves nothing for the next click`() = aFinishedPressLeavesNothing(phone = false)

    @Test
    fun `on the phone a finished press leaves nothing for the next click`() = aFinishedPressLeavesNothing(phone = true)

    private fun aSleepingMachineIsOnlyWoken(phone: Boolean) {
        brew(phone)
        // The check that got in the way: a start needs a scale, and none is connected.
        VmHarness.bridge(vm).setStartSettings(false, true, false)
        // The link is up, as the BLE manager reports it: a wake waits for one.
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).idleSleep(idleSleepInputJson(linkInput(true)), android.os.SystemClock.elapsedRealtime().toULong()))
        de1(SLEEP, 0)
        chip("brew-coffee").assertTextContains("Wake")
        chip("brew-coffee").performClick()
        settle()
        chip("brew-coffee").assertTextContains("Waking…")
        // A wake waits out the guard after a profile upload, which may only just have ended here.
        VmHarness.advance(2_000)
        settle()
        assertEquals(listOf(IDLE), asked, "one wake, no shot")
        assertNull(vm.ui.value.shotStartError, "no scale message")
        assertFalse(vm.ui.value.shotStarting)
        de1(IDLE, 0)
        chip("brew-coffee").assertTextContains("Coffee")
        // Asleep again, with no wake asked for.
        de1(SLEEP, 0)
        chip("brew-coffee").assertTextContains("Wake")
    }

    @Test
    fun `on the tablet Coffee shows Wake while the DE1 sleeps, and one tap only wakes it`() = aSleepingMachineIsOnlyWoken(phone = false)

    @Test
    fun `on the phone Coffee shows Wake while the DE1 sleeps, and one tap only wakes it`() = aSleepingMachineIsOnlyWoken(phone = true)

    private fun aWakeTouchedAsItWokeDoesNothing(phone: Boolean) {
        brew(phone)
        de1(SLEEP, 0)
        chip("brew-coffee").performTouchInput { down(center) }
        de1(IDLE, 0)
        chip("brew-coffee").performTouchInput { up() }
        settle()
        assertTrue(asked.isEmpty(), "neither an Idle nor a shot: $asked")
        assertFalse(vm.ui.value.shotStarting, "no shot begins")
    }

    @Test
    fun `on the tablet a Wake touched as the DE1 woke does nothing`() = aWakeTouchedAsItWokeDoesNothing(phone = false)

    @Test
    fun `on the phone a Wake touched as the DE1 woke does nothing`() = aWakeTouchedAsItWokeDoesNothing(phone = true)

    private companion object {
        const val SLEEP = 0
        const val IDLE = 2
        const val STEAM = 5
        const val HOT_WATER = 6
        const val FLUSH = 15
    }
}
