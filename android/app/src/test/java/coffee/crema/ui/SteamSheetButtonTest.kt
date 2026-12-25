package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.core.EventMaintenanceProgressInner
import coffee.crema.core.MachineState
import coffee.crema.core.MaintenancePhase
import coffee.crema.core.MmrRegister
import coffee.crema.core.NotificationSource
import coffee.crema.core.RecipePage
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RunClock
import coffee.crema.core.RunHolds
import coffee.crema.core.RunPhase
import coffee.crema.core.StartPolicy
import coffee.crema.core.SteamStopBy
import coffee.crema.core.WriteTarget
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

    /** The screen is up. Before that `compose.waitForIdle()` has nothing to wait for, and takes two real seconds to say so (#881). */
    private var shown = false

    private fun settle(vm: MainViewModel) {
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        if (shown) compose.waitForIdle()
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

    private fun ghcInfo(vm: MainViewModel, word: Int) = feed(vm, NotificationSource.DE1_MMR_READ, ByteArray(20).also {
        it[1] = 0x80.toByte(); it[2] = 0x38; it[3] = 0x1C
        it[4] = word.toByte(); it[5] = (word shr 8).toByte()
    })

    /** What the test lays over the view model's state. */
    private var over by mutableStateOf<MainUiState.() -> MainUiState>({ this })

    private fun uiStore(vm: MainViewModel) = MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore

    /** An idle DE1 with this GhcInfo (null: not read), and the sheet open on it. */
    private fun open(ghc: Int?): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
        clock = SystemClock.elapsedRealtime().toULong() + 1_000uL
        state(vm, IDLE, 0)
        ghc?.let { ghcInfo(vm, it) }
        uiStore(vm).update { it.copy(bleState = De1BleManager.State.READY) }
        vm.steamMilk.openCalibration()
        compose.setContent {
            val ui by vm.ui.collectAsState()
            CremaTheme { CalibrateSteamSheet(ui.over(), vm, wide = true) }
        }
        shown = true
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
    fun `at a group head there is no button, at rest, steaming or puffing`() = noButton(3)

    /** The app may start steam on this one, but its Stop isn't known to end it, and Brew shows none. */
    @Test
    fun `nor with a controller the app can start past`() = noButton(4)

    @Test
    fun `before the GhcInfo read there is no button`() = noButton(null)

    private fun noButton(ghc: Int?) {
        val vm = open(ghc)
        stateWithoutButton(vm)
    }

    private fun stateWithoutButton(vm: MainViewModel) {
        button.assertDoesNotExist()
        state(vm, STEAM, 7)
        assertNotNull(vm.ui.value.steamRun(), "steaming")
        button.assertDoesNotExist()
        state(vm, STEAM, PUFFING)
        button.assertDoesNotExist()
        state(vm, IDLE, 0)
        button.assertDoesNotExist()
    }

    @Test
    fun `another DE1 has no button until its own GhcInfo is read`() {
        val vm = open(ghc = 0)
        button.assertTextEquals("Steam")
        // The link manager's reset for another DE1. The last one's registers are still in the UI.
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).reset())
        settle(vm)
        assertEquals(0u, vm.ui.value.de1MachineInfo[MmrRegister.GhcInfo])
        stateWithoutButton(vm)
        ghcInfo(vm, 4)
        button.assertDoesNotExist()
        ghcInfo(vm, 0)
        button.assertTextEquals("Steam").assertIsEnabled()
    }

    /** A disconnect drops the registers, and the core keeps the policy until another DE1 comes. */
    @Test
    fun `a missing register is not a DE1 without group head controls`() {
        val vm = open(ghc = 0)
        over = { copy(de1Device = de1Device.copy(de1MachineInfo = emptyMap())) }
        settle(vm)
        assertEquals(StartPolicy.AppStart, vm.ui.value.startPolicy)
        button.assertDoesNotExist()
    }

    @Test
    fun `Steam waits while the DE1 does anything else, or isn't there`() {
        val vm = open(ghc = 0)
        for (busy in listOf(ESPRESSO, HOT_WATER, FLUSH, DESCALE)) {
            state(vm, busy, 5)
            button.assertTextEquals("Steam").assertIsNotEnabled()
            state(vm, IDLE, 0)
        }
        val link = over
        for (busy in listOf<MainUiState.() -> MainUiState>(
            { copy(bleState = De1BleManager.State.CONNECTING) },
            { copy(shotStarting = true) },
            { copy(shotInProgress = true) },
            { copy(maintenanceRun = EventMaintenanceProgressInner(MachineState.Descale, MaintenancePhase.WaitingForPreheat, 0u, 5u, 0f, 0u, 1u, true)) },
            { copy(guidedBrew = guidedBrew.copy(phase = "running")) },
            { copy(recipeRun = RecipeRunUi(boot = AppBootKind.Recipes, view = liveRun)) },
        )) {
            over = { busy(link()) }
            settle(vm)
            button.assertTextEquals("Steam").assertIsNotEnabled()
        }
        over = link
        settle(vm)
        button.assertIsEnabled()
    }

    @Test
    fun `Steam waits for a flow that was asked for, until it begins or doesn't`() {
        val vm = open(ghc = 0)
        for (ask in listOf(vm::hotWater, vm::flush, vm::steam)) {
            ask()
            settle(vm)
            button.assertTextEquals("Steam").assertIsNotEnabled()
            // Never began: free again as Try again comes.
            tick(vm, 6)
            button.assertIsEnabled()
            ask()
            settle(vm)
            button.assertIsNotEnabled()
            vm.stopShot()
            settle(vm)
            button.assertIsEnabled()
        }
        vm.hotWater()
        settle(vm)
        state(vm, HOT_WATER, 5)
        state(vm, IDLE, 0)
        button.assertIsEnabled()
        // From Sleep it goes out behind an Idle, which isn't the end of the wait.
        state(vm, SLEEP, 0)
        vm.hotWater()
        settle(vm)
        state(vm, IDLE, 0)
        button.assertIsNotEnabled()
        state(vm, HOT_WATER, 5)
        // Asked for again while it runs: nothing new is on its way.
        vm.hotWater()
        settle(vm)
        state(vm, IDLE, 0)
        button.assertIsEnabled()
        // The link drops while it waits: the view model forgets the state, and the next link reports it anew.
        vm.hotWater()
        settle(vm)
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).de1LinkLost())
        uiStore(vm).update { it.copy(machineStateName = null) }
        settle(vm)
        button.assertTextEquals("Steam").assertIsNotEnabled()
        state(vm, IDLE, 0)
        button.assertIsEnabled()
    }

    /** A shot from the group head or a remote, between the button's drawing and the tap. */
    @Test
    fun `a tap on a button drawn before a shot began sends nothing`() {
        val vm = open(ghc = 0)
        var sent = 0
        vm.de1WritesForTest = { target, _, _ -> if (target == WriteTarget.De1RequestedState) sent++ }
        fun tapAsShotBegins(label: String) {
            button.assertTextEquals(label).assertIsEnabled()
            val drawn = assertNotNull(button.fetchSemanticsNode().config[SemanticsActions.OnClick].action)
            // No frame is drawn until the tap is handled.
            compose.mainClock.autoAdvance = false
            state(vm, ESPRESSO, 5)
            sent = 0
            drawn()
            compose.mainClock.autoAdvance = true
            settle(vm)
            assertEquals(0, sent, "$label reached the shot")
            state(vm, IDLE, 0)
        }
        tapAsShotBegins("Steam")
        state(vm, STEAM, 7)
        tapAsShotBegins("Stop")
        state(vm, STEAM, 7)
        state(vm, STEAM, PUFFING)
        tapAsShotBegins("Purge")
        // Nothing moved on: each still sends.
        button.performScrollTo().performClick()
        settle(vm)
        assertEquals(1, sent, "Steam")
        state(vm, STEAM, 7)
        sent = 0
        button.performClick()
        settle(vm)
        assertEquals(1, sent, "Stop")
    }

    private val liveRun = RecipeRunView(
        runId = "run:1", recipeId = "recipe:1", recipeName = "Test pour", phase = RunPhase.Running,
        page = RecipePage.entries.first(),
        steps = emptyList(), clock = RunClock(0, 0, true),
        holds = RunHolds(de1Awake = true, saver = true, screen = true, keepAlive = true, flashBlocked = true, reloadWaits = false),
    )

    private companion object {
        const val SLEEP = 0; const val IDLE = 2; const val STEAM = 5; const val PUFFING = 20
        const val ESPRESSO = 4; const val HOT_WATER = 6; const val DESCALE = 10; const val FLUSH = 15
    }
}
