package coffee.crema.ui

import android.app.Application
import androidx.compose.runtime.collectAsState
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isSelected
import androidx.compose.ui.test.performClick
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
import coffee.crema.machine.CommandOutcome
import coffee.crema.machine.MachineActions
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
 * `Frame.Vessels` between them. The remote picks from the hub's containers,
 * and the hub's core decides. An older hub's remote reads as before.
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
        id = "container:$name", name = name, emptyG = emptyG, shape = shape, usualScale = if (shape == ContainerShape.DoseCup) UsualScale.Dose else UsualScale.Any, usualContents = contents, createdAt = 1, updatedAt = 1,
    )

    private fun on(c: Container, offsetG: Float? = -c.emptyG, contents: String? = null) = RelayedVessel(
        container = c, otherNames = emptyList(), unrecognised = false, anySaved = true, offsetG = offsetG,
        measure = MeasureView(scale = ScaleRole.Cup, contents = contents, target = null, stepG = 0f, vesselTotalG = 0f, scaleZeroG = 0f, ledger = emptyList()),
    )

    private val glass = container("Example glass", 350f, ContainerShape.Glass)
    private val jug = container("Example jug", 226f, ContainerShape.Jug, contents = "milk")
    private val doseCup = container("Example dosing cup", 42.6f, ContainerShape.DoseCup)
    private val unknown = RelayedVessel(otherNames = emptyList(), unrecognised = true, anySaved = true)
    private val follow = DoseFollowView(status = DoseFollowStatus.Waiting, liveG = 0f, scaleName = "Example scale")
    private val doseScale = DoseScaleSnapshot(connected = true, name = "Example scale")

    private fun edit(vm: MainViewModel, f: (MainUiState) -> MainUiState) {
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore).update(f)
    }

    /** The hub's cup scale, relayed to the remote, reads [g]. */
    private fun cupReads(vm: MainViewModel, g: Float) {
        VesselScale.link(vm, ScaleRole.Cup, ScaleBleManager.State.READY)
        VmHarness.idleUntil("the scale's link") { vm.ui.value.scaleState == ScaleBleManager.State.READY }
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

    /** A remote whose hub takes picks, with the glass on its cup scale. */
    private val picking = RemoteFixture.S.copy(vessels = VesselsSnapshot(cup = on(glass)), containers = listOf(glass, jug, doseCup))

    private fun picks() = fixture.handled.filter { "ontainer" in it.first }

    /** Hold the weight: the hub's containers for that scale; pick, clear, and no editing. */
    private fun picksFromTheHubs(vm: MainViewModel) {
        fun open() {
            tile("36.4").performTouchInput { longClick() }
            compose.waitForIdle()
            compose.onNodeWithText("Which container?").assertExists()
        }
        open()
        compose.onAllNodesWithText("Edit containers…").assertCountEquals(0)
        compose.onAllNodesWithText("Example dosing cup").assertCountEquals(0)
        compose.onNode(isSelected() and hasText("Example glass", substring = true)).assertExists()
        compose.onNodeWithText("Example jug").performClick()
        VmHarness.idleUntil("the pick at the hub") { picks().size == 1 }
        compose.waitForIdle()
        compose.onAllNodesWithText("Which container?").assertCountEquals(0)
        // Shown once the hub says so.
        assertEquals("Example glass", drawn(vm)?.chip)
        fixture.pushVessels(VesselsSnapshot(cup = on(jug)))
        assertEquals("Example jug · milk", drawn(vm)?.chip)
        fixture.pushVessels(VesselsSnapshot(cup = on(glass)))
        compose.waitForIdle()
        open()
        compose.onNodeWithText("No container").performClick()
        VmHarness.idleUntil("the clear at the hub") { picks().size == 2 }
        assertEquals(listOf("pickContainer" to "cup,${jug.id}", "pickContainer" to "cup,"), picks())
        assertNull(vm.live.value.cupVessel.source, "never this device's own")
        // A shot closes the picker, as on the hub.
        compose.waitForIdle()
        open()
        edit(vm) { it.copy(machineStateName = coffee.crema.core.MachineState.Espresso) }
        compose.waitForIdle()
        compose.onAllNodesWithText("Which container?").assertCountEquals(0)
    }

    @Test
    fun `tablet Brew on a remote picks from the hub's containers`() {
        val vm = remote()
        fixture.push(picking)
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        cupReads(vm, 386.4f)
        picksFromTheHubs(vm)
    }

    @Test
    @Config(qualifiers = "w400dp-h860dp")
    fun `phone Brew on a remote picks from the hub's containers`() {
        val vm = remote()
        fixture.push(picking)
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }
        cupReads(vm, 386.4f)
        picksFromTheHubs(vm)
    }

    @Test
    fun `an unknown container asks on a remote, and the hub's refusal is said`() {
        val vm = remote()
        fixture.push(picking.copy(vessels = VesselsSnapshot(cup = unknown)))
        cupReads(vm, 386.4f)
        assertEquals("Which container?", drawn(vm)?.chip)
        assertEquals(true, drawn(vm)?.line != "pick it on the hub")
        fixture.dispatch = { _, _ -> Result.failure(IllegalStateException("That container isn’t on the hub any more")) }
        vm.pickContainer(ScaleRole.Cup, "container:gone")
        VmHarness.idleUntil("the hub's reason") { VmHarness.log(vm).any { "isn’t on the hub any more" in it } }
        assertEquals("Which container?", drawn(vm)?.chip)
    }

    @Test
    fun `a view-only remote picks nothing`() {
        fixture.viewOnly = true
        val vm = remote()
        fixture.push(picking)
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        cupReads(vm, 386.4f)
        showsAndPicksNothing(vm)
        vm.pickContainer(ScaleRole.Cup, jug.id)
        VmHarness.idle()
        assertEquals(emptyList(), picks())
        fixture.pushVessels(VesselsSnapshot(cup = unknown))
        assertEquals("pick it on the hub", drawn(vm)?.line)
    }

    /** What the hub answered a pick with, once its lane ran it. */
    private fun answered(vm: MainViewModel, pick: kotlinx.coroutines.Deferred<CommandOutcome>): CommandOutcome {
        VmHarness.settleCup(vm)
        VmHarness.idleUntil("the hub's answer") { pick.isCompleted }
        return kotlinx.coroutines.runBlocking { pick.await() }
    }

    /** The hub's side: its core decides, the outcome carries its reason, and no scale is written. */
    @Test
    fun `a hub applies a remote's pick or says why not, and tares nothing`() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        assertNull(vm.saveContainer(null, ContainerDraft(name = "Example glass", emptyG = 350f, shape = ContainerShape.Glass)))
        VmHarness.settleCup(vm)
        val id = vm.ui.value.containers.single().id
        // Its remotes get its containers to pick from.
        val sent = coreJson.decodeFromString(coffee.crema.settings.ConfigSnapshot.serializer(), VmHarness.remoteConfig(vm).configSnapshotJson())
        assertEquals(listOf(id), sent.containers?.map { it.id })
        val actions = MainViewModel::class.java.getDeclaredField("machineActions").apply { isAccessible = true }.get(vm) as MachineActions
        val scale = VesselScale(vm)
        fun pick(container: String?, role: ScaleRole = ScaleRole.Cup): String? =
            (answered(vm, actions.applyContainerPick(role, container)) as? CommandOutcome.Refused)?.reason
        scale.hold(0.0)
        scale.hold(500.0)
        assertNull(pick(id))
        assertEquals(id, vm.live.value.cupVessel.containerId)
        scale.hold(500.0)
        assertEquals("150.0", drawn(vm)?.number)
        assertEquals("That container isn’t on the hub any more", pick("container:gone"))
        assertEquals(id, vm.live.value.cupVessel.containerId)
        assertNull(pick(null))
        assertNull(drawn(vm))
        assertEquals("That scale isn’t connected to the hub", pick(id, ScaleRole.Dose))
        scale.link(ScaleRole.Cup, ScaleBleManager.State.CONNECTING)
        assertEquals("That scale isn’t connected to the hub", pick(id))
        assertNull(vm.live.value.cupVessel.containerId)
        scale.link(ScaleRole.Cup, ScaleBleManager.State.READY)
        assertEquals(emptyList(), scale.tares.toList(), "no pick wrote to a scale")
        // A shot from here, with its own tare: the pick changes nothing.
        val bridge = VmHarness.bridge(vm)
        for (s in listOf(byteArrayOf(2, 0), byteArrayOf(4, 5))) VmHarness.deliverCoreOutput(vm, bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, s, 10_000uL))
        VmHarness.settleCup(vm)
        val before = scale.tares.toList()
        assertEquals("Can’t change the container during a shot", pick(id))
        assertEquals("Can’t change the container during a shot", pick(null))
        assertNull(vm.live.value.cupVessel.containerId)
        assertEquals(before, scale.tares.toList())
    }

    /** Picked on the hub, then on a remote, while the lane is busy: the later pick is
     *  what the hub's core has, and what it shows. */
    @Test
    fun `a remote's pick waits its turn behind the hub's own`() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        assertNull(vm.saveContainer(null, ContainerDraft(name = "Example glass", emptyG = 350f, shape = ContainerShape.Glass)))
        assertNull(vm.saveContainer(null, ContainerDraft(name = "Example mug", emptyG = 200f, shape = ContainerShape.Mug)))
        VmHarness.settleCup(vm)
        val (first, second) = vm.ui.value.containers.map { it.id }
        val actions = MainViewModel::class.java.getDeclaredField("machineActions").apply { isAccessible = true }.get(vm) as MachineActions
        val scale = VesselScale(vm)
        scale.hold(0.0)
        scale.hold(500.0)
        val busy = java.util.concurrent.CountDownLatch(1)
        VmHarness.coreLane(vm).post { busy.await(10, java.util.concurrent.TimeUnit.SECONDS) }
        vm.pickContainer(ScaleRole.Cup, first)
        val pick = actions.applyContainerPick(ScaleRole.Cup, second)
        assertEquals(false, pick.isCompleted, "answered before it ran")
        busy.countDown()
        assertEquals(CommandOutcome.Accepted, answered(vm, pick))
        assertEquals(second, VmHarness.bridge(vm).activeVessel("cup"))
        assertEquals(second, vm.live.value.cupVessel.containerId)
    }

    /** Back on a new session, the picker waits for that session's containers. */
    @Test
    fun `a remote picks only from this session's snapshot`() {
        // No DE1 on the hub: connecting to it writes the status from other threads,
        // and makes the hub send its snapshot again, each at its own time.
        fixture.hubHoldsDe1 = false
        val vm = remote()
        fixture.push(picking)
        assertEquals(true, vm.ui.value.picksVessels)
        edit(vm) { it.copy(mirror = it.mirror?.welcomed("Kitchen tablet")) }
        // vm.ui follows the state on the main looper: after another thread's write it
        // shows the state from before until the looper runs.
        VmHarness.idle()
        assertEquals(false, vm.ui.value.picksVessels)
        fixture.push(picking)
        assertEquals(true, vm.ui.value.picksVessels)
    }

    /** Two matches: the chip's tap picks the other, as on the hub; with two of that name, the picker opens. */
    @Test
    fun `a tap on a remote's chip switches to the other match`() {
        val vm = remote()
        val both = on(glass).copy(otherNames = listOf(jug.name))
        fixture.push(picking.copy(vessels = VesselsSnapshot(cup = both)))
        cupReads(vm, 386.4f)
        var opened = 0
        fun tap() = coffee.crema.ui.components.onVesselChip(vm, vm.ui.value, ScaleRole.Cup, drawn(vm)) { opened++ }
        tap()
        VmHarness.idleUntil("the pick at the hub") { picks().isNotEmpty() }
        assertEquals(listOf("pickContainer" to "cup,${jug.id}"), picks())
        assertEquals(0, opened)
        fixture.push(picking.copy(vessels = VesselsSnapshot(cup = both), containers = listOf(glass, jug, jug.copy(id = "container:twin"))))
        tap()
        assertEquals(1, opened)
        assertEquals(1, picks().size)
    }

    @Test
    fun `a remote's pick leaves the hub as its own picker does`() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        assertNull(vm.saveContainer(null, ContainerDraft(name = "Example glass", emptyG = 350f, shape = ContainerShape.Glass)))
        assertNull(vm.saveContainer(null, ContainerDraft(name = "Example mug", emptyG = 200f, shape = ContainerShape.Mug)))
        VmHarness.settleCup(vm)
        val (first, second) = vm.ui.value.containers.map { it.id }
        val actions = MainViewModel::class.java.getDeclaredField("machineActions").apply { isAccessible = true }.get(vm) as MachineActions
        val scale = VesselScale(vm)
        // From the first container on the scale: what is shown at once, and on the readings after it.
        fun after(pick: () -> Unit): List<Any?> {
            scale.hold(0.0)
            scale.hold(500.0)
            vm.pickContainer(ScaleRole.Cup, first)
            VmHarness.settleCup(vm)
            pick()
            VmHarness.settleCup(vm)
            val atOnce = vm.live.value.cupVessel
            scale.hold(500.0)
            return listOf(atOnce, vm.live.value.cupVessel, drawn(vm))
        }
        for (id in listOf(first, second, null)) {
            val own = after { vm.pickContainer(ScaleRole.Cup, id) }
            assertEquals(id, (own[0] as VesselView).containerId)
            assertEquals(own, after { assertEquals(CommandOutcome.Accepted, answered(vm, actions.applyContainerPick(ScaleRole.Cup, id))) }, "$id")
        }
        assertEquals(emptyList(), scale.tares.toList(), "no pick wrote to a scale")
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
        val run = RecipeRunView(
            runId = "run:example", recipeId = "recipe:example", recipeName = "Example brew", phase = coffee.crema.core.RunPhase.Running,
            page = coffee.crema.core.RecipePage.Manual, weighsOn = DeviceRole.DoseScale, steps = emptyList(),
            clock = coffee.crema.core.RunClock(0, 0, true), holds = coffee.crema.core.RunHolds(de1Awake = true, saver = true, screen = true, keepAlive = true, flashBlocked = true, reloadWaits = false),
        )
        fixture.push(
            RemoteFixture.S.copy(
                doseFollow = follow.copy(liveG = 18.3f), doseScale = doseScale,
                recipeRun = coreJson.encodeToJsonElement(RecipeRunView.serializer(), run),
            ),
        )
        compose.setContent {
            CremaTheme {
                val ui = vm.ui.collectAsState().value
                coffee.crema.ui.brewlog.HubRunBody(vm, ui, run, wide = false, weightTileActions(vm, ui, coffee.crema.ui.components.VesselSheetState()))
            }
        }
        compose.waitForIdle()
        compose.onNodeWithText("18.3").assertExists()
        // The hub's run weighs there: the tap says why, and asks the hub for no tare.
        compose.onNode(hasTestTag("recipe-run-dose")).performClick()
        VmHarness.idle()
        assertEquals(listOf("Can’t tare mid-brew · the targets would shift"), vm.ui.value.userMessages)
        assertEquals(emptyList(), fixture.handled.toList())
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
