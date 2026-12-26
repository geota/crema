package coffee.crema.ui

import coffee.crema.core.CremaBridge
import coffee.crema.machine.MachineCommand
import coffee.crema.machine.QcField
import coffee.crema.settings.Setting
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.Runnable
import kotlin.coroutines.CoroutineContext
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertSame
import kotlin.test.assertTrue

/**
 * What a config command does on the device that owns the config, and the
 * setters' guards, through [MachineConfigController] alone: the callbacks are
 * recorded in order, and the host core stands behind the bridge. The lane only
 * counts what is queued on it, so nothing here waits on another thread.
 */
class MachineConfigControllerTest {
    private val calls = mutableListOf<String>()
    private val logs = mutableListOf<String>()
    private val state = MutableStateFlow(MainUiState())
    private var refusing: Setting? = null

    /** The bridge's steam setters, in order, around the host core. */
    private val steamCalls = mutableListOf<String>()
    private val bridge = object : CremaBridge() {
        override fun setSteamTime(seconds: Float): String {
            steamCalls += "setSteamTime($seconds)"
            return super.setSteamTime(seconds)
        }

        override fun setSteamHotwaterTargets(targetsJson: String): String {
            steamCalls += "setSteamHotwaterTargets"
            return super.setSteamHotwaterTargets(targetsJson)
        }
    }

    /** The state the stop targets were last pushed from. */
    private var pushed: MainUiState? = null

    /** Tasks queued on the core lane: a write that was sent counts. They run
     *  only in [runLane], here on the test's thread. */
    private var laneTasks = 0
    private val laneQueue = ArrayDeque<Runnable>()
    private val laneDispatcher = object : CoroutineDispatcher() {
        override fun dispatch(context: CoroutineContext, block: Runnable) {
            laneTasks += 1
            laneQueue += block
        }
    }

    /** Run what is queued on the lane, in order. */
    private fun runLane() {
        while (laneQueue.isNotEmpty()) laneQueue.removeFirst().run()
    }
    private val scope = CoroutineScope(Job())

    private var mayFollowWater = true

    private val controller = MachineConfigController(
        lane = CoreLane(
            scope = scope,
            currentLinks = { testLinks() },
            json = coreJson,
            log = { logs += it },
            writeDe1 = { _, _, _, _, _, _ -> true },
            writeScale = {},
            profileWriteFailed = { "" },
            dispatcher = laneDispatcher,
        ),
        bridge = bridge, // the host build of the core
        json = coreJson,
        uiState = { state.value },
        updateUi = { transform -> state.update(transform) },
        effectiveState = { state.value.effective() },
        appendLog = { logs += it },
        refusesOwnEdit = { setting -> setting == refusing },
        persistPrefs = { calls += "persistPrefs" },
        pushConfig = { calls += "pushConfig" },
        profileJson = { null },
        persistLibrary = { calls += "persistLibrary" },
        onBagSelected = { id, before, relayed -> calls += "linkedProfile($id, before=$before${if (relayed) ", relayed" else ""})"; null },
        onGrinderSelected = { calls += "grinderSelected($it)" },
        pushStopTargets = { s -> pushed = s; calls += "pushStopTargets" },
        refreshStopTargetProjection = { calls += "refreshStopTargetProjection" },
        pushStartSettings = { calls += "pushStartSettings" },
        configureIdleSleep = { calls += "configureIdleSleep($it)" },
        mayFollowWater = { mayFollowWater },
    )

    @Test
    fun `no hot water follows a shot from a headless window, whatever the setting says`() {
        val on = MainUiState().let { it.copy(machineSettings = it.machineSettings.copy(waterAfterShot = true)) }
        assertEquals(true, controller.settingsForCore(on).waterAfterShot)
        mayFollowWater = false
        assertEquals(null, controller.settingsForCore(on).waterAfterShot)
        assertEquals(on.commonSettings().copy(waterAfterShot = null), controller.settingsForCore(on), "nothing else changes")
    }

    @AfterTest
    fun tearDown() = scope.coroutineContext[Job]!!.cancel()

    /** #1095: a steam time edit is the user's own (`set_steam_time`), which
     *  wins over a time set from milk weight; the other packet fields still
     *  go in the targets. */
    @Test
    fun `a steam time edit goes as the user's, the steam temperature in the targets`() {
        controller.commitConfig(MachineCommand.SetQc(QcField.STEAM_TIME, 33f))
        controller.commitConfig(MachineCommand.SetQc(QcField.STEAM_TEMP, 150f))
        assertEquals(emptyList(), steamCalls, "the core is called on the lane (#1256)")
        runLane()
        assertEquals(listOf("setSteamTime(33.0)", "setSteamHotwaterTargets"), steamCalls)
    }

    @Test
    fun `a new active profile persists, then its recipe becomes the stop targets`() {
        controller.commitConfig(MachineCommand.SetActiveProfile("p"))
        assertEquals(listOf("persistPrefs", "pushStopTargets"), calls)
    }

    @Test
    fun `a new active bean persists the library, pushes it to mirrors, then loads its linked profile`() {
        controller.commitConfig(MachineCommand.SetActiveBean("b"))
        assertEquals(listOf("persistLibrary", "pushConfig", "linkedProfile(b, before=null)"), calls)
    }

    /** FINAL N7: the commit learns the bag selected before the pick, so the core can make a re-pick a no-op. */
    @Test
    fun `a bag pick's commit gets the bag selected before it`() {
        state.update { it.copy(activeBeanId = "a") }
        val pick = MachineCommand.SetActiveBean("b")
        controller.showConfig(pick)
        controller.commitConfig(pick)
        val again = MachineCommand.SetActiveBean("b")
        controller.showConfig(again)
        controller.commitConfig(again)
        assertEquals(
            listOf("linkedProfile(b, before=a)", "linkedProfile(b, before=b)"),
            calls.filter { it.startsWith("linkedProfile") },
        )
    }

    @Test
    fun `clearing the active bean loads no linked profile`() {
        controller.commitConfig(MachineCommand.SetActiveBean(null))
        assertEquals(listOf("persistLibrary", "pushConfig"), calls)
    }

    @Test
    fun `the dial debounces the desired profile before mirrors hear of it`() {
        controller.commitConfig(MachineCommand.AdjustCup(coffee.crema.core.CupChanges(dose = 18f, yield = 36f, brewTemp = 92f)))
        // Mirrors hear of it from the core's CupChanged, not a read before the lane applied it (#915).
        assertEquals(listOf("pushStopTargets"), calls)
    }

    @Test
    fun `resetting the brew override drops the debounce`() {
        controller.commitConfig(MachineCommand.ResetCup())
        assertEquals(listOf("pushStopTargets"), calls)
    }

    @Test
    fun `the core toggles persist`() {
        controller.commitConfig(MachineCommand.SetStopOnWeight(true))
        controller.commitConfig(MachineCommand.SetAutoTare(true))
        assertEquals(listOf("persistPrefs", "persistPrefs"), calls)
        assertEquals(emptyList(), logs)
    }

    @Test
    fun `grind is recorded and never reaches the machine`() {
        controller.commitConfig(MachineCommand.SetGrind("12"))
        assertEquals(listOf("persistPrefs"), calls)
        assertEquals(0, laneTasks)
    }

    @Test
    fun `a quick control persists before its write goes on the lane`() {
        for (field in listOf(QcField.STEAM_FLOW, QcField.FLUSH_TIME, QcField.FLUSH_TEMP, QcField.STEAM_TEMP)) {
            calls.clear()
            laneTasks = 0
            controller.commitConfig(MachineCommand.SetQc(field, 2f))
            assertEquals("persistPrefs", calls.first(), "$field")
            assertEquals(1, laneTasks, "$field")
        }
    }

    @Test
    fun `core inputs follow the state they are given, not this device's own`() {
        val own = state.value
        val shown = own.copy(machineSettings = own.machineSettings.copy(idleSleepMin = own.idleSleepMin + 7))
        controller.pushCoreInputs(shown)
        assertSame(shown, pushed)
        assertEquals(listOf("pushStopTargets", "configureIdleSleep(${shown.idleSleepMin})"), calls)
        // The packet's new hot-water target reaches the mirrors once the core took it, on the lane.
        runLane()
        assertEquals(listOf("pushStopTargets", "configureIdleSleep(${shown.idleSleepMin})", "pushConfig"), calls)
        assertEquals(emptyList(), logs)
    }

    @Test
    fun `a remote refuses every gated setter, with no own value and no machine write`() {
        val gated: List<Pair<Setting, () -> Unit>> = listOf(
            Setting.HEATER_VOLTAGE to { controller.setHeaterVoltage(230) },
            Setting.LINE_FREQUENCY to { controller.setLineFrequency(50f) },
            Setting.MAX_SHOT_DURATION to { controller.setMaxShotDuration(30f) },
            Setting.WATER_REFILL_POINT to { controller.setWaterRefillPointMm(10f) },
            Setting.FAN_THRESHOLD to { controller.setFanThreshold(40f) },
            Setting.REQUIRE_SCALE to { controller.setRequireScale(true) },
            Setting.STEAM_TWO_TAP to { controller.setSteamTwoTap(true) },
            Setting.PRE_FLUSH to { controller.setPreFlush(true) },
            Setting.STEAM_PURGE to { controller.setSteamPurge(true) },
        )
        val before = state.value
        for ((setting, set) in gated) {
            refusing = setting
            set()
            assertSame(before, state.value, "$setting")
            assertEquals(emptyList(), calls, "$setting")
            assertEquals(0, laneTasks, "$setting")
        }
    }

    @Test
    fun `heater voltage takes only 120 or 230`() {
        controller.setHeaterVoltage(240)
        assertEquals(0, laneTasks)
        assertTrue(logs.single().startsWith("Heater voltage 240 ignored"))
        controller.setHeaterVoltage(230)
        assertEquals(2, laneTasks, "the write, then its read-back")
    }

    @Test
    fun `line frequency takes only auto, 50 or 60`() {
        val before = state.value
        controller.setLineFrequency(55f)
        assertSame(before, state.value)
        assertTrue(logs.single().startsWith("Line frequency 55.0 ignored"))
        assertEquals(emptyList(), calls)
        controller.setLineFrequency(50f)
        assertEquals(50f, state.value.lineFreqOverride)
        // Saved (#651), then sent to mirrors.
        assertEquals(listOf("persistPrefs", "pushConfig"), calls)
    }
}
