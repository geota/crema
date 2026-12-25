package coffee.crema.widget

import android.app.AlarmManager
import android.app.Application
import androidx.glance.appwidget.testing.unit.runGlanceAppWidgetUnitTest
import androidx.glance.testing.unit.hasTextEqualTo
import androidx.test.core.app.ApplicationProvider
import coffee.crema.MachineNotices
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.proxy.Golden
import coffee.crema.core.MachineState
import coffee.crema.core.RecipeRelayFields
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RunClock
import coffee.crema.core.RunPhase
import coffee.crema.core.StepKindName
import coffee.crema.core.SubState
import coffee.crema.core.WidgetAction
import coffee.crema.core.WidgetShot
import coffee.crema.core.WidgetSnapshot
import coffee.crema.core.WidgetUnits
import coffee.crema.ui.LiveTelemetry
import coffee.crema.settings.MirroredSettings
import coffee.crema.ui.MainUiState
import coffee.crema.ui.RecipeRunUi
import coffee.crema.ui.coreJson
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The home-screen widget's shell (#824): its snapshot, its file, its drawing and its taps. The words are the core's (`widget.rs`). */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class WidgetTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val file get() = File(app.noBackupFilesDir, WidgetStore.FILE_NAME)
    private val view get() = WidgetStore.drawing.value.view

    @Before
    fun setUp() = WidgetStore.resetForTest(placed = true)

    @After
    fun tearDown() = WidgetStore.resetForTest(placed = false)

    private fun ready(at: Long = System.currentTimeMillis()) = WidgetSnapshot(
        capturedAtMs = at, connected = true, state = MachineState.Idle, substate = SubState.Ready, firmwareUpdate = false, canPower = false,
        groupC = 92f, profile = "Example profile", bean = "Example bag", doseG = 18f, yieldG = 40f,
        lastShot = WidgetShot(id = "shot:1", endedAtMs = at - 3_600_000, durationS = 29f, yieldG = 40f),
        units = WidgetUnits(temp = "C", weight = "g", pressure = "bar", volume = "ml"), theme = "dark",
    )

    private fun record(s: WidgetSnapshot) = runBlocking { WidgetStore.record(app) { s } }

    @Test
    fun `a snapshot outlives the process, and goes stale on its own alarm`() {
        record(ready())
        assertEquals("Ready", view.medium.title)
        val alarm = assertNotNull(shadowOf(app.getSystemService(AlarmManager::class.java)).nextScheduledAlarm)
        assertEquals(AlarmManager.RTC, alarm.type, "never wakes the device")
        assertEquals(view.redrawAtMs, alarm.triggerAtTime)

        WidgetStore.resetForTest(placed = true)
        runBlocking { WidgetStore.redraw(app) }
        assertEquals("Ready", view.medium.title)
        assertFalse(view.stale)
    }

    @Test
    fun `an old snapshot reads as stale`() {
        record(ready(System.currentTimeMillis() - 12 * 60_000))
        assertTrue(view.stale)
    }

    @Test
    fun `no file, or one that can't be read, is not connected`() {
        runBlocking { WidgetStore.redraw(app) }
        assertEquals("Not connected", view.medium.title)
        file.writeText("{")
        WidgetStore.resetForTest(placed = true)
        runBlocking { WidgetStore.redraw(app) }
        assertEquals("Not connected", view.medium.title)
        record(ready())
        assertEquals("Ready", view.medium.title, "and the next snapshot replaces it")
    }

    @Test
    fun `the session's end leaves the last shot and nothing live`() {
        record(ready())
        runBlocking { WidgetStore.disconnected(app) }
        assertEquals("Not connected", view.medium.title)
        assertEquals("shot:1", WidgetStore.drawing.value.shotId)
        assertFalse("Idle" in file.readText())
    }

    @Test
    fun `erase forgets the last shot`() {
        record(ready())
        assertEquals(emptyList(), runBlocking { WidgetStore.erase(app) })
        assertFalse(file.exists())
        assertNull(WidgetStore.drawing.value.shotId)
        assertEquals("Not connected", view.medium.title)
    }

    private fun facts() = WidgetFacts(nowMs = 1_000_000, elapsedMs = 50_000, firmwareUpdate = false, canPower = false, asking = null, warmupModel = { "" }, shot = { null })

    @Test
    fun `with no link nothing live is in the snapshot`() {
        val s = widgetSnapshotOf(
            MainUiState(machineStateName = MachineState.Espresso, shotInProgress = true),
            LiveTelemetry(headTemp = 92f, waterLevelMm = 30f), facts(),
        )
        assertFalse(s.connected)
        assertEquals(listOf(null, null, null, null), listOf(s.state, s.groupC, s.tankMl, s.run))
    }

    @Test
    fun `a run starts on the wall clock`() {
        val ui = MainUiState(bleState = De1BleManager.State.READY, shotInProgress = true, modeStartedAtMs = 38_000)
        val live = LiveTelemetry(shotElapsedMs = 9_000, scaleWeightG = 12f, shotVolume = 20f)
        val shot = assertNotNull(widgetSnapshotOf(ui.copy(machineStateName = MachineState.Espresso), live, facts()).run)
        assertEquals(991_000, shot.startedAtMs)
        assertNull(shot.weightG, "no scale is connected: its last reading isn't this shot's")
        assertEquals(20f, shot.volumeMl)
        val steam = assertNotNull(widgetSnapshotOf(ui.copy(machineStateName = MachineState.Steam), live, facts()).run)
        assertEquals(988_000, steam.startedAtMs)
        assertNotNull(steam.targetS)
    }

    /** The run of the core's golden, 57 s in at [facts]' now. */
    private val run: RecipeRunView = coreJson
        .decodeFromJsonElement<RecipeRunView>(coreJson.parseToJsonElement(Golden.require("config-snapshot/recipe-fields.json")).jsonObject.getValue("recipeRun"))
        .let { it.copy(phase = RunPhase.Running, current = it.steps.first().id, clock = RunClock(elapsedMs = 7_000, atMs = 950_000, running = true)) }

    @Test
    fun `the recipe on Brew is in the snapshot, the hub's on a remote`() {
        val ui = MainUiState(bleState = De1BleManager.State.READY, recipeRun = RecipeRunUi(view = run))
        fun of(ui: MainUiState) = widgetSnapshotOf(ui, LiveTelemetry(), facts()).recipe
        val recipe = assertNotNull(of(ui))
        assertEquals(run.recipeName to 943_000L, recipe.name to recipe.startedAtMs)
        assertEquals(run.steps.first().label to run.steps.size.toUInt(), recipe.step?.label to recipe.step?.of)
        assertNull(of(ui.copy(recipeRun = RecipeRunUi(view = run.copy(phase = RunPhase.Done)))), "it is over")
        assertNull(of(ui.copy(recipeRun = RecipeRunUi(view = run.copy(runId = null)))), "a preview")
        assertNull(of(ui.copy(bleState = De1BleManager.State.IDLE)))

        val remote = ui.copy(recipeRun = RecipeRunUi(), mirror = MirroredSettings(recipes = RecipeRelayFields(recipeRun = run)))
        assertEquals(run.recipeName, of(remote)?.name)
        assertNull(of(remote.copy(mirror = remote.mirror?.reconnectingNow())), "the hub's run stands still here")
    }

    @Test
    fun `a hand step draws the recipe, its step and a running clock`() {
        val hand = run.copy(steps = run.steps.map { it.copy(kind = StepKindName.Pour, label = "Pour", primary = "to 162 g") })
        val s = widgetSnapshotOf(
            MainUiState(bleState = De1BleManager.State.READY, machineStateName = MachineState.Idle, recipeRun = RecipeRunUi(view = hand)),
            LiveTelemetry(), facts(),
        )
        val shift = System.currentTimeMillis() - s.capturedAtMs
        record(s.copy(capturedAtMs = s.capturedAtMs + shift, recipe = s.recipe?.let { it.copy(startedAtMs = it.startedAtMs?.plus(shift)) }))
        val drawing = WidgetStore.drawing.value
        assertTrue(view.medium.timer)
        runGlanceAppWidgetUnitTest {
            setContext(app)
            setAppWidgetSize(CremaWidget.MEDIUM)
            provideComposable { WidgetContent(drawing) }
            onNode(hasTextEqualTo(run.recipeName)).assertExists()
            onNode(hasTextEqualTo("Pour · to 162 g")).assertExists()
        }
    }

    @Test
    fun `each size draws its own panel`() {
        record(ready())
        val drawing = WidgetStore.drawing.value
        for ((size, panel) in listOf(CremaWidget.SMALL to view.small, CremaWidget.MEDIUM to view.medium, CremaWidget.run { LARGE.tall() } to view.large)) {
            runGlanceAppWidgetUnitTest {
                setContext(app)
                setAppWidgetSize(size)
                provideComposable { WidgetContent(drawing) }
                val words = listOf(panel.eyebrow, panel.title, panel.corner, panel.name, panel.value) + panel.lines + panel.buttons.map { it.label }
                words.filter { it.isNotEmpty() }.distinct().forEach { onNode(hasTextEqualTo(it)).assertExists() }
            }
        }
    }

    @Test
    fun `a tap opens the page or the shot, and MainActivity takes no other page`() {
        fun opened(action: WidgetAction, id: String?) = MachineNotices.takeDestination(openIntent(app, action, id))
        val id = "shot:01919999-0000-7000-8000-000000000001"
        assertEquals(MachineNotices.Destination.Page("brew"), opened(WidgetAction.OpenBrew, id))
        assertEquals(MachineNotices.Destination.Page("history"), opened(WidgetAction.OpenHistory, id))
        assertEquals(MachineNotices.Destination.History(id), opened(WidgetAction.RateShot, id))
        assertEquals(MachineNotices.Destination.Page("history"), opened(WidgetAction.RateShot, null))
        val other = openIntent(app, WidgetAction.OpenBrew, null).putExtra(MachineNotices.EXTRA_OPEN_PAGE, "debug")
        assertNull(MachineNotices.takeDestination(other))
    }
}
