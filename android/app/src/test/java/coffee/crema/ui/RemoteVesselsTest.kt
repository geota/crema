package coffee.crema.ui

import android.app.Application
import androidx.compose.runtime.collectAsState
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performTouchInput
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.Container
import coffee.crema.core.ContainerDraft
import coffee.crema.core.ContainerShape
import coffee.crema.core.DeviceRole
import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import coffee.crema.core.MeasureView
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RelayedVessel
import coffee.crema.core.ScaleRole
import coffee.crema.core.UsualScale
import coffee.crema.settings.DoseScaleSnapshot
import coffee.crema.settings.MirroredSettings
import coffee.crema.settings.VesselsSnapshot
import coffee.crema.settings.VesselsUpdate
import coffee.crema.ui.components.ScaleTabContent
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

/**
 * The hub's containers on a paired remote (#677): its scales read net there
 * too, with the container's name and line, from the hub's snapshot and the
 * `Frame.Vessels` between them. The remote picks none, and an older hub's
 * remote reads as before.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class RemoteVesselsTest {
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()
    private val fixture = RemoteFixture(store)

    @After fun tearDown() {
        VmHarness.end(store)
        fixture.kill()
    }

    private fun container(name: String, emptyG: Float, shape: ContainerShape, contents: String? = null) = Container(
        id = "container:$name", name = name, emptyG = emptyG, shape = shape, usualScale = UsualScale.Any, usualContents = contents, createdAt = 1, updatedAt = 1,
    )

    private fun on(c: Container, offsetG: Float? = -c.emptyG, contents: String? = null) = RelayedVessel(
        container = c, otherNames = emptyList(), unrecognised = false, anySaved = true, offsetG = offsetG,
        measure = MeasureView(scale = ScaleRole.Cup, contents = contents, target = null, stepG = 0f, vesselTotalG = 0f, scaleZeroG = 0f, ledger = emptyList()),
    )

    private val glass = container("Example glass", 350f, ContainerShape.Glass)
    private val doseCup = container("Example dosing cup", 42.6f, ContainerShape.DoseCup)
    private val unknown = RelayedVessel(otherNames = emptyList(), unrecognised = true, anySaved = true)
    private val follow = DoseFollowView(status = DoseFollowStatus.Waiting, liveG = 0f, scaleName = "Example scale")
    private val doseScale = DoseScaleSnapshot(connected = true, name = "Example scale")

    private fun edit(vm: MainViewModel, f: (MainUiState) -> MainUiState) {
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore).update(f)
    }

    /** The hub's cup scale, relayed to the remote, reads [g]. */
    private fun cupReads(vm: MainViewModel, g: Float) {
        edit(vm) { it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(state = ScaleBleManager.State.READY))) }
        @Suppress("UNCHECKED_CAST")
        (MainViewModel::class.java.getDeclaredField("_live").apply { isAccessible = true }.get(vm) as MutableStateFlow<LiveTelemetry>)
            .update { it.copy(scaleWeightG = g) }
        compose.waitForIdle()
    }

    private fun remote() = fixture.start(own = RemoteFixture.P.copy(weightUnit = "g"))

    private fun drawn(vm: MainViewModel, role: ScaleRole = ScaleRole.Cup) = vm.ui.value.vesselReadout(vm.live.value, role)

    private fun tile(number: String) = compose.onNode(hasText(number, substring = true) and hasClickAction())

    @Test
    fun `a remote reads the net of the hub's container`() {
        val vm = remote()
        // An older hub says nothing of containers: the scale's own weight.
        fixture.push()
        cupReads(vm, 386.4f)
        assertNull(drawn(vm))
        assertEquals(386.4f, vm.ui.value.restingWeightG(null, vm.live.value))

        fixture.push(RemoteFixture.S.copy(vessels = VesselsSnapshot(cup = on(glass))))
        drawn(vm).let {
            assertEquals("Example glass", it?.chip)
            assertEquals("36.4", it?.number)
            assertEquals("gross 386.4 g · tap to tare", it?.line)
            assertEquals(36.4f, assertNotNull(vm.ui.value.restingWeightG(it, vm.live.value)), 0.01f)
        }
        // A tare on the hub: the scale reads 0, and the glass has what it had.
        val tared = on(glass, offsetG = 36.4f)
        fixture.pushVessels(VesselsSnapshot(cup = tared.copy(measure = tared.measure?.copy(scaleZeroG = 386.4f))))
        cupReads(vm, 0f)
        assertEquals("0.0" to "Tared · 36.4 g in Example glass", drawn(vm)?.let { it.number to it.line })
        // Milk is no coffee yield here either.
        fixture.pushVessels(VesselsSnapshot(cup = on(glass, contents = "milk")))
        cupReads(vm, 500f)
        assertEquals(0f, vm.ui.value.restingWeightG(drawn(vm), vm.live.value))
        // Gone.
        fixture.pushVessels(VesselsSnapshot())
        assertNull(drawn(vm))
        assertNull(vm.live.value.cupVessel.source, "never this device's own")
        assertEquals(emptyList(), VmHarness.ownState(vm).containers.filter { it.name.startsWith("Example") })
    }

    /** The chip and the net show; neither the chip nor a long press picks. */
    private fun showsAndPicksNothing(vm: MainViewModel) {
        compose.onNodeWithText("Example glass").assertExists()
        compose.onAllNodes(hasText("Example glass") and hasClickAction() and hasText("36.4", substring = true).not()).assertCountEquals(0)
        tile("36.4").performTouchInput { longClick() }
        compose.waitForIdle()
        compose.onAllNodesWithText("Which container?").assertCountEquals(0)
        assertEquals(emptyList(), fixture.handled.filter { "ontainer" in it.first })
    }

    @Test
    fun `tablet Brew on a remote shows the hub's container, and Yield leaves it out`() {
        val vm = remote()
        fixture.push(RemoteFixture.S.copy(vessels = VesselsSnapshot(cup = on(glass))))
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        cupReads(vm, 386.4f)
        compose.onNodeWithText("gross 386.4 g · tap to tare", substring = true).assertExists()
        compose.onAllNodesWithText("386.4").assertCountEquals(0)
        showsAndPicksNothing(vm)
        fixture.pushVessels(VesselsSnapshot(cup = unknown))
        compose.waitForIdle()
        compose.onNodeWithText("pick it on the hub", substring = true).assertExists()
    }

    @Test
    @Config(qualifiers = "w400dp-h860dp")
    fun `phone Brew on a remote shows the hub's container`() {
        val vm = remote()
        fixture.push(RemoteFixture.S.copy(vessels = VesselsSnapshot(cup = on(glass))))
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }
        cupReads(vm, 386.4f)
        showsAndPicksNothing(vm)
    }

    @Test
    @Config(qualifiers = "w400dp-h1200dp")
    fun `Devices on a remote reads the hub's dose scale, with and without a container`() {
        val vm = remote()
        fixture.push(RemoteFixture.S.copy(doseFollow = follow.copy(liveG = 18.3f), doseScale = doseScale, vessels = VesselsSnapshot()))
        compose.setContent { CremaTheme { ScaleTabContent(vm, vm.ui.collectAsState().value, wide = false, onConnect = {}) } }
        compose.waitForIdle()
        compose.onNodeWithText("18.3").assertExists()
        // Its follow is net already: the row says so, and the reading has the cup.
        fixture.pushVessels(VesselsSnapshot(dose = on(doseCup)))
        compose.waitForIdle()
        compose.onNodeWithText("Example dosing cup").assertExists()
        compose.onNodeWithText("18.3").assertExists()
        compose.onNodeWithText("no tare needed", substring = true).assertExists()
        assertEquals(60.9f, assertNotNull(vm.ui.value.doseReadingG(vm.live.value)), 0.01f)
        // The hub's dose scale goes.
        fixture.pushDoseFollow(follow.copy(status = DoseFollowStatus.Stale, liveG = null), doseScale.copy(connected = false))
        assertNull(vm.ui.value.doseReadingG(vm.live.value))
        assertNull(drawn(vm, ScaleRole.Dose))
    }

    @Test
    fun `the hub's recipe step on the dose scale reads its weight on a remote`() {
        val vm = remote()
        fixture.push(RemoteFixture.S.copy(doseFollow = follow.copy(liveG = 18.3f), doseScale = doseScale))
        val run = RecipeRunView(
            runId = "run:example", recipeId = "recipe:example", recipeName = "Example brew", phase = coffee.crema.core.RunPhase.Running,
            page = coffee.crema.core.RecipePage.Manual, weighsOn = DeviceRole.DoseScale, steps = emptyList(),
            clock = coffee.crema.core.RunClock(0, 0, true), holds = coffee.crema.core.RunHolds(de1Awake = true, saver = true, screen = true, keepAlive = true, flashBlocked = true, reloadWaits = false),
        )
        compose.setContent { CremaTheme { coffee.crema.ui.brewlog.HubRunBody(vm, vm.ui.collectAsState().value, run, wide = false) } }
        compose.waitForIdle()
        compose.onNode(hasTestTag("recipe-run-dose")).assertExists()
        compose.onNodeWithText("18.3").assertExists()
    }

    /** What the hub sends is its own readout's, so a remote with the same reading draws the same. */
    @Test
    fun `the hub sends the container on its scale, and its live dose weight`() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        assertNull(vm.saveContainer(null, ContainerDraft(name = "Example glass", emptyG = 350f, shape = ContainerShape.Glass)))
        VmHarness.settleCup(vm)
        val scale = VesselScale(vm)
        scale.hold(0.0)
        assertEquals(VesselsSnapshot(), vm.ui.value.vesselsSnapshot(vm.live.value))
        scale.hold(350.0)
        scale.hold(452.0)
        val own = assertNotNull(drawn(vm))
        val sent = vm.ui.value.vesselsSnapshot(vm.live.value)
        assertEquals(-350f, sent.cup?.offsetG)
        val remote = MainUiState(
            multiDevice = MultiDeviceUi(proxyRole = "secondary"),
            mirror = MirroredSettings().vesselsApplied(VesselsUpdate(1, sent)),
        )
        assertEquals(own, remote.vesselReadout(LiveTelemetry(scaleWeightG = 452f), ScaleRole.Cup))
        assertEquals(emptyList(), scale.tares.toList())

        val hub = MainUiState(doseFollow = follow)
        assertEquals(18f, hub.hubDoseFollow(LiveTelemetry(doseScaleWeightG = 60.6f, doseScaleNetG = 18f))?.liveG)
        assertEquals(60.6f, hub.hubDoseFollow(LiveTelemetry(doseScaleWeightG = 60.6f))?.liveG)
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun `an offset goes out at once, and measures at most twice a second`() = runTest {
        val vessels = MutableSharedFlow<VesselsSnapshot?>()
        val sent = mutableListOf<Pair<Long, Boolean>>()
        val job = launch { vessels.sendVessels(500, { currentTime }) { sent += currentTime to it } }
        runCurrent()
        fun poured(g: Float, offset: Float = -350f) =
            VesselsSnapshot(cup = on(glass, offsetG = offset).let { it.copy(measure = it.measure?.copy(stepG = g, vesselTotalG = g)) })
        vessels.emit(poured(0f))
        runCurrent()
        assertEquals(listOf(0L to false), sent)
        // Milk going in at 10 Hz: a change every 100 ms, and nothing starves.
        for (i in 1..12) {
            advanceTimeBy(100)
            vessels.emit(poured(i.toFloat()))
            runCurrent()
        }
        assertEquals(listOf(0L, 500L, 1000L), sent.map { it.first })
        // A tare, 200 ms after the last one: now.
        vessels.emit(poured(12f, offset = 12f))
        runCurrent()
        assertEquals(1200L to false, sent.last())
        // A cup on the dose scale takes the dose scale's weight along.
        advanceTimeBy(10)
        vessels.emit(poured(12f, offset = 12f).copy(dose = on(doseCup)))
        runCurrent()
        assertEquals(1210L to true, sent.last())
        // The last measure always arrives.
        vessels.emit(poured(13f, offset = 12f).copy(dose = on(doseCup)))
        advanceTimeBy(501)
        assertEquals(1710L to false, sent.last())
        assertEquals(6, sent.size)
        job.cancel()
    }
}
