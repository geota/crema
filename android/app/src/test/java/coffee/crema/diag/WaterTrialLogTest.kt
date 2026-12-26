package coffee.crema.diag

import coffee.crema.core.Command
import coffee.crema.core.CommandWriteCharacteristicInner
import coffee.crema.core.CommandWriteScaleInner
import coffee.crema.core.CoreOutput
import coffee.crema.core.Event
import coffee.crema.core.EventMachineStateChangedInner
import coffee.crema.core.EventScaleReadingInner
import coffee.crema.core.EventShotStopTimedInner
import coffee.crema.core.MachineState
import coffee.crema.core.SubState
import coffee.crema.core.WriteTarget
import coffee.crema.ui.CoreLane
import coffee.crema.ui.coreJson
import coffee.crema.ui.testLinks
import java.io.File
import kotlin.io.path.createTempDirectory
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest

/** The nightly's log of the hot water after a shot (#864): whole drinks, and nothing between them. */
@OptIn(ExperimentalCoroutinesApi::class)
class WaterTrialLogTest {
    private val root = createTempDirectory("water-trial").toFile()
    private val dir = File(root, WaterTrialLog.DIR)
    private var now = 1_000_000L
    private val log = WaterTrialLog(dir, about = { "About" }, follows = { null }, mono = { now }, wall = { now })

    @AfterTest
    fun tearDown() {
        root.deleteRecursively()
    }

    private fun state(state: MachineState) =
        log.saw(CoreOutput(listOf(Event.MachineStateChanged(EventMachineStateChangedInner(state, SubState.Ready))), emptyList()))

    private fun weigh(g: Float) = log.saw(CoreOutput(listOf(Event.ScaleReading(EventScaleReadingInner(weight = g, flow = 0f))), emptyList()))

    private fun request(state: UByte) = log.saw(
        CoreOutput(emptyList(), listOf(Command.WriteCharacteristic(CommandWriteCharacteristicInner(WriteTarget.De1RequestedState, listOf(state))))),
    )

    private fun later(s: Int) {
        now += s * 1_000L
    }

    private fun drinks() = dir.listFiles().orEmpty().size

    @Test
    fun `a drink runs from its shot until 90 s after the water was asked for`() {
        weigh(1f)
        assertNull(log.export(), "nothing before a shot")
        state(MachineState.Espresso)
        later(30)
        weigh(36.4f)
        log.saw(CoreOutput(listOf(Event.ShotStopTimed(EventShotStopTimedInner(-40))), emptyList()))
        state(MachineState.Idle)
        later(4)
        request(6u)
        log.wrote("De1RequestedState", byteArrayOf(6), true)
        state(MachineState.HotWater)
        later(20)
        state(MachineState.Idle)
        later(69)
        weigh(145f)
        later(1)
        weigh(999f)
        val text = assertNotNull(log.export())
        assertTrue("30.000  scale      36.4 g" in text, text)
        assertTrue("took the stop 40 ms after it reported the shot's end" in text, text)
        assertTrue("command    De1RequestedState 06  (hot water)" in text, text)
        assertTrue("written  De1RequestedState 06" in text, text)
        assertTrue("145.0 g" in text, "up to 90 s after the request")
        assertFalse("999.0 g" in text, "and no longer")
        assertFalse("still going" in text)
        assertEquals(1, drinks())
    }

    @Test
    fun `a shot with no water ends 90 s after it, and a new shot starts a new drink`() {
        state(MachineState.Espresso)
        later(30)
        state(MachineState.Idle)
        later(10)
        state(MachineState.Espresso)
        assertEquals(1, drinks(), "the first is kept")
        later(30)
        state(MachineState.Idle)
        later(90)
        weigh(1f)
        assertEquals(2, drinks())
    }

    @Test
    fun `a drink asked for is kept at once, so ending Crema doesn't lose it`() {
        state(MachineState.Espresso)
        later(30)
        state(MachineState.Idle)
        request(6u)
        assertEquals(1, drinks())
        val text = assertNotNull(log.export())
        assertEquals(1, Regex("== Shot at").findAll(text).count(), "the one still going is listed once")
        assertTrue("still going" in text)
    }

    @Test
    fun `a write that throws is logged as not written, and still throws`() {
        state(MachineState.Espresso)
        assertTrue(log.logged("Scale", byteArrayOf(1)) { true })
        assertFalse(log.logged("De1RequestedState", byteArrayOf(6)) { false })
        assertFailsWith<IllegalStateException> { log.logged("Scale", byteArrayOf(2)) { error("its link ended") } }
        assertFailsWith<IllegalStateException> { null.logged("Scale", byteArrayOf(2)) { error("in any other build") } }
        val text = assertNotNull(log.export())
        assertEquals(
            listOf("written  Scale 01", "NOT WRITTEN  De1RequestedState 06", "NOT WRITTEN  Scale 02"),
            text.lines().filter { "ritten" in it || "WRITTEN" in it }.map { it.trim().removePrefix("0.000  ") },
        )
    }

    /** The log sits on the core's lane and in the path of every write. */
    @Test
    fun `a log that fails anywhere never holds up an output or a write`() = runTest {
        val broken = WaterTrialLog(
            dir, about = { error("about") }, follows = { error("follows") }, inBackground = { error("background") }, mono = { now }, wall = { now },
        )
        val written = mutableListOf<Byte>()
        val states = mutableListOf<MachineState>()
        val lane = CoreLane(
            scope = this,
            json = coreJson,
            log = {},
            writeDe1 = { target, bytes, _, _, _, _ -> broken.logged(target.string, bytes) { written.add(bytes[0]) } },
            writeScale = { bytes -> broken.logged("Scale", bytes) { written.add(bytes[0]) } },
            profileWriteFailed = { """{"events":[],"commands":[]}""" },
            currentLinks = { testLinks() },
            dispatcher = StandardTestDispatcher(testScheduler),
            outputSeen = broken::saw,
        )
        lane.on<Event.MachineStateChanged> { states += it.content.state }
        fun output(state: MachineState, vararg commands: Command) = CoreOutput(
            listOf(Event.WaterFollowChanged, Event.MachineStateChanged(EventMachineStateChangedInner(state, SubState.Ready)), Event.WaterFollowChanged),
            commands.toList(),
        )
        val water = Command.WriteCharacteristic(CommandWriteCharacteristicInner(WriteTarget.De1RequestedState, listOf(6u)))
        val tare = Command.WriteScale(CommandWriteScaleInner(listOf(3u)))
        lane.applyOutput(output(MachineState.Espresso, tare), lane.currentLinks())
        lane.applyOutput(output(MachineState.Idle, water), lane.currentLinks())
        // Its end, and a new shot over one still going.
        later(91)
        lane.applyOutput(output(MachineState.Espresso), lane.currentLinks())
        lane.applyOutput(output(MachineState.Idle), lane.currentLinks())
        lane.applyOutput(output(MachineState.Espresso), lane.currentLinks())
        advanceUntilIdle()
        assertEquals(listOf(MachineState.Espresso, MachineState.Idle, MachineState.Espresso, MachineState.Idle, MachineState.Espresso), states)
        assertEquals(listOf<Byte>(3, 6), written.sorted())
        val text = assertNotNull(broken.export())
        assertTrue("(no details)" in text && "log        failed" in text, text)
    }

    @Test
    fun `only the newest are kept, and an erase drops them all`() {
        repeat(WaterTrialLog.KEEP + 3) {
            state(MachineState.Espresso)
            later(30)
            state(MachineState.Idle)
            later(91)
        }
        weigh(1f)
        assertEquals(WaterTrialLog.KEEP, drinks())
        state(MachineState.Espresso)
        log.erase()
        assertEquals(0, drinks())
        assertNull(log.export())
    }

    @Test
    fun `a write still queued at an erase never brings the drink back`() {
        val queued = mutableListOf<() -> Unit>()
        val slow = WaterTrialLog(dir, { "About" }, { null }, inBackground = { queued += it }, mono = { now }, wall = { now })
        slow.saw(CoreOutput(listOf(Event.MachineStateChanged(EventMachineStateChangedInner(MachineState.Espresso, SubState.Ready))), emptyList()))
        slow.saw(CoreOutput(emptyList(), listOf(Command.WriteCharacteristic(CommandWriteCharacteristicInner(WriteTarget.De1RequestedState, listOf(6u))))))
        assertEquals(1, queued.size)
        slow.erase()
        queued.forEach { it() }
        assertEquals(0, drinks())
    }
}
