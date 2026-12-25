package coffee.crema.ui.components

import android.app.Application
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import coffee.crema.core.CalibrationPoint
import coffee.crema.core.CalibrationSource
import coffee.crema.core.SteamCalibrationFlow
import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.SteamMilkView
import coffee.crema.core.SteamNotSet
import coffee.crema.core.SteamRunView
import coffee.crema.core.SteamTopUp
import coffee.crema.ui.SheetSteam
import coffee.crema.ui.SteamCalibrationDraft
import coffee.crema.ui.SteamDone
import coffee.crema.ui.SteamMilkUi
import coffee.crema.ui.SteamNote
import coffee.crema.ui.SteamStepCard
import coffee.crema.ui.theme.CremaTheme
import kotlin.test.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The steam cards and the calibration sheet (#848): what shows, and what each tap does. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w800dp-h1280dp")
class SteamMilkCardsTest {
    @get:Rule val compose = createComposeRule()
    private val taps = mutableListOf<String>()

    private fun show(content: @Composable () -> Unit) = compose.setContent { CremaTheme { content() } }
    private fun gone(text: String) = compose.onNodeWithText(text).assertDoesNotExist()
    private fun shown(text: String) = compose.onNodeWithText(text).assertIsDisplayed()

    private val running = SteamRunView(stopsAtS = 34f, milkG = 142f, appStop = true, canStopSooner = true, puffing = false)
    private var run by mutableStateOf(running)
    private var wide by mutableStateOf(false)

    /** #856: the runner's Steam card, before it steams and in the minute after. */
    @Test
    fun `a recipe's Steam step shows the milk, then the time and the wand, then Top up`() {
        var card by mutableStateOf(SteamStepCard(SteamStepCard.Kind.Weigh, "Add 130 g milk", "Small jug"))
        var groupHead by mutableStateOf(false)
        var done by mutableStateOf<SteamDone?>(null)
        show {
            Column {
                SteamStepBody(card, 0.7f, groupHead, onCalibrate = { taps += "calibrate" })
                done?.let { SteamAfter(it, onTopUp = { taps += "topUp" }, onStart = { taps += "start" }) }
            }
        }
        shown("Add 130 g milk")
        compose.onNode(hasContentDescription("Milk in the jug")).assertIsDisplayed()
        gone("Wand in the milk, then start steam.")
        card = SteamStepCard(SteamStepCard.Kind.Set, "Steam set · 28 s", "128 g milk in Small jug", ready = true)
        shown("Wand in the milk, then start steam.")
        groupHead = true
        shown("Press Steam on the group head.")
        card = SteamStepCard(SteamStepCard.Kind.NotSet, "Steam time not set", "1.2 ml/s isn’t calibrated.", calibrate = true, ready = true)
        compose.onNodeWithText("Calibrate").performClick()
        done = SteamDone(steamedS = 28.4f)
        shown("Steamed 28 s")
        compose.onNodeWithText("Top up 5 s").performClick()
        done = SteamDone(steamedS = 28.4f, topUp = SteamTopUp.Set)
        gone("Top up 5 s")
        compose.onNodeWithText("Start steam").performClick()
        assertEquals(listOf("calibrate", "topUp", "start"), taps)
    }

    @Test
    fun `steaming offers minus 5 s and Stop, then Purge while it puffs, on phone and tablet`() {
        show { SteamRunCard(run, 12_000, wide, "g", onStopSooner = { taps += "sooner" }, onStop = { taps += "stop" }) }
        for (tablet in listOf(false, true)) {
            wide = tablet
            run = running
            shown("142 g milk · stops at 34 s")
            compose.onNodeWithText("−5 s").performClick()
            compose.onNodeWithText("Stop").performClick()
            assertEquals(listOf("sooner", "stop"), taps)
            run = run.copy(canStopSooner = false)
            compose.onNodeWithText("−5 s").assertIsNotEnabled()
            compose.onNodeWithText("Stop").assertIsEnabled()
            run = run.copy(puffing = true)
            shown("Lift the jug away")
            gone("Stop")
            compose.onNodeWithText("Purge").performClick()
            assertEquals("stop", taps.last(), "Purge is the same request")
            taps.clear()
        }
    }

    @Test
    fun `at a group head there is no button, only where to stop`() {
        run = running.copy(appStop = false, canStopSooner = false)
        show { SteamRunCard(run, 12_000, wide, "g", onStopSooner = {}, onStop = {}) }
        for (tablet in listOf(false, true)) {
            wide = tablet
            run = run.copy(puffing = false)
            shown("Stop at the group head.")
            gone("Stop"); gone("−5 s")
            run = run.copy(puffing = true)
            gone("Purge")
        }
    }

    @Test
    fun `a remote has Stop but no minus 5 s`() {
        show { SteamRunCard(run, 12_000, wide, "g", onStopSooner = null, onStop = { taps += "stop" }) }
        for (tablet in listOf(false, true)) {
            wide = tablet
            gone("−5 s")
            compose.onNodeWithText("Stop").performClick()
        }
        assertEquals(listOf("stop", "stop"), taps)
    }

    @Test
    fun `after a steam Top up is offered once, then says to steam again`() {
        var done by mutableStateOf(SteamDone(34f, 142f))
        show { SteamDoneCard(done, wide, "g", onTopUp = { taps += "top up" }) }
        for (tablet in listOf(false, true)) {
            wide = tablet
            done = SteamDone(34f, 142f)
            shown("Steamed 34 s"); shown("142 g milk"); shown("Wipe the wand. The DE1 purged it.")
            compose.onNodeWithText("Top up 5 s").performClick()
            done = done.copy(topUp = SteamTopUp.Waiting)
            compose.onNodeWithText("Top up 5 s").assertIsNotEnabled()
            done = done.copy(topUp = SteamTopUp.Set)
            shown("Set to 5 s"); shown("Wand back in the milk · press Steam")
            gone("Top up 5 s")
        }
        assertEquals(listOf("top up", "top up"), taps)
    }

    @Test
    fun `the note says a time that was set, or why none was and how to calibrate`() {
        var note by mutableStateOf(SteamNote(milkG = 142f, jug = "Small jug", seconds = 34f))
        show { SteamNoteCard(note, wide, "g", onCalibrate = { taps += "calibrate" }) }
        shown("Steam set · 34 s"); shown("142 g milk")
        wide = true
        shown("142 g milk in Small jug")
        for (tablet in listOf(false, true)) {
            wide = tablet
            note = SteamNote(milkG = 142f, notSet = SteamNotSet.NotCalibrated)
            shown("Steam time not set"); shown("This DE1 isn't calibrated.")
            compose.onNodeWithText("Calibrate").performClick()
            note = SteamNote(milkG = 32f, notSet = SteamNotSet.TooLittle)
            gone("Calibrate")
        }
        assertEquals(listOf("calibrate", "calibrate"), taps)
    }

    @Test
    fun `a remote's line has no Calibrate`() {
        val steam = SteamMilkUi(SteamMilkView(status = SteamMilkStatus.NotCalibrated, milkG = 142f))
        var calibrate by mutableStateOf<(() -> Unit)?>({ taps += "calibrate" })
        show { SteamCardLine(steam, null, "g", steaming = false, onCalibrate = calibrate) }
        compose.onNodeWithText("Calibrate").performClick()
        assertEquals(listOf("calibrate"), taps)
        calibrate = null
        shown("142 g milk")
        gone("Calibrate")
    }

    /** [label] pressed, [change] while it is held, then let go: what the press did. */
    private fun heldOver(label: String, change: () -> Unit): List<String> {
        taps.clear()
        val node = compose.onNodeWithText(label)
        val at = node.fetchSemanticsNode().boundsInRoot.center
        val root = compose.onAllNodes(isRoot()).onLast() // the sheet's own window, over the screen's
        root.performTouchInput { down(at) }
        compose.waitForIdle()
        change()
        compose.waitForIdle()
        root.performTouchInput { up() }
        compose.waitForIdle()
        return taps.toList()
    }

    /** The jug is still under the wand as the steam ends: that press must not purge. */
    @Test
    fun `a press begun on Stop never lands as Purge on the steam card`() {
        show { SteamRunCard(run, 12_000, wide, "g", onStopSooner = null, onStop = { taps += "stop" }) }
        for (tablet in listOf(false, true)) {
            wide = tablet
            run = running
            assertEquals(listOf("stop"), heldOver("Stop") {}, "an ordinary press")
            assertEquals(emptyList(), heldOver("Stop") { run = running.copy(puffing = true) })
            shown("Purge")
        }
    }

    @Test
    fun `nor on the sheet, where a press lands only on the label it began on`() {
        var button by mutableStateOf(SheetSteam.Stop)
        show {
            CalibrateSteamSheet(
                SteamMilkUi(SteamMilkView(status = SteamMilkStatus.NoMilk, flowMlS = 1.2f)), SteamCalibrationDraft(openedAtMs = 0), {},
                null, null, "g", "C", wide = true, timerHeld = true, exampleG = null,
                preview = { _, _ -> null }, save = { null }, onClose = {}, button = button, onButton = { taps += it.name },
            )
        }
        for (from in SheetSteam.entries) for (to in SheetSteam.entries) {
            button = from
            assertEquals(if (from == to) listOf(from.name) else emptyList(), heldOver(from.name) { button = to }, "$from held as it became $to")
        }
    }

    // ── The calibration sheet ─────────────────────────────────────────────

    private fun field(tag: String) = compose.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag(tag)))

    @Test
    fun `the sheet fills in from the scale and the steam, and saves the point`() {
        val steam = SteamMilkUi(SteamMilkView(status = SteamMilkStatus.Set, milkG = 150f, flowMlS = 1.2f))
        var draft by mutableStateOf(SteamCalibrationDraft(openedAtMs = 0, milkWeighedG = 150f))
        var liveS by mutableStateOf<Int?>(null)
        val saved = mutableListOf<CalibrationPoint>()
        show {
            CalibrateSteamSheet(
                steam, draft, { draft = it(draft) }, liveS, "Small jug", "g", "C", wide = true, timerHeld = true, exampleG = 142f,
                preview = { _, g -> 34f.also { assertEquals(142f, g) } }, save = { saved += it; null }, onClose = { taps += "closed" },
            )
        }
        shown("Steady in Small jug. Start with it fridge-cold.")
        shown("The DE1’s timer is at 120 s while this is open, so it won’t stop first. Your own time comes back after.")
        compose.onNodeWithText("Save").assertIsNotEnabled()
        draft = draft.copy(timeSteamedS = 36f)
        shown("150 g in 36 s at 1.2 ml/s, so 142 g would steam for 34 s.")
        compose.onNodeWithText("≈\u00A065\u00A0°C").performScrollTo().performClick()
        compose.onNodeWithText("Save").performScrollTo().performClick()
        assertEquals(listOf(Triple(150f, 36f, 65f) to CalibrationSource.Guided), saved.map { Triple(it.milkG, it.seconds, it.finishC) to it.source })
        assertEquals(listOf("closed"), taps)
    }

    @Test
    fun `while steam runs, Time counts it read-only and Save waits, also over an old time`() {
        val steam = SteamMilkUi(SteamMilkView(status = SteamMilkStatus.NoMilk, flowMlS = 1.2f))
        var draft by mutableStateOf(SteamCalibrationDraft(openedAtMs = 0, milkWeighedG = 150f, timeTyped = "48"))
        var liveS by mutableStateOf<Int?>(null)
        show {
            CalibrateSteamSheet(
                steam, draft, { draft = it(draft) }, liveS, null, "g", "C", wide = true, timerHeld = true, exampleG = null,
                preview = { _, _ -> null }, save = { null }, onClose = {},
            )
        }
        field("steam-time").assertTextEquals("48")
        compose.onNodeWithText("Save").assertIsEnabled()
        for (s in listOf(0, 21, 22)) {
            liveS = s
            compose.onNode(hasText("$s") and hasAnyAncestor(hasTestTag("steam-time"))).assertIsDisplayed()
            compose.onNodeWithText("Save").assertIsNotEnabled()
        }
        compose.onNode(hasAnyAncestor(hasTestTag("steam-time")) and hasSetTextAction()).assertDoesNotExist()
        shown("The DE1’s timer is at 120 s while this is open, so it won’t stop first. Your own time comes back after.")
        liveS = null
        draft = draft.copy(timeSteamedS = 36f, timeTyped = null)
        field("steam-time").assertTextEquals("36")
        compose.onNodeWithText("Save").assertIsEnabled()
    }

    @Test
    fun `a refused point stays open with the core's reason`() {
        val steam = SteamMilkUi(SteamMilkView(status = SteamMilkStatus.NoMilk, flowMlS = 2.4f))
        var draft by mutableStateOf(SteamCalibrationDraft(openedAtMs = 0))
        show {
            CalibrateSteamSheet(steam, draft, { draft = it(draft) }, null, null, "g", "C", wide = true, timerHeld = false, exampleG = null, preview = { _, _ -> null }, save = { "Calibrated at four flows already" }, onClose = { taps += "closed" })
        }
        field("steam-milk").performTextReplacement("150")
        field("steam-time").performTextReplacement("36")
        shown("150 g in 36 s at 2.4 ml/s.")
        compose.onNodeWithText("Save").performScrollTo().performClick()
        shown("Calibrated at four flows already")
        assertEquals(emptyList(), taps)
        compose.onNodeWithText("Cancel").performScrollTo().performClick()
        assertEquals(listOf("closed"), taps)
    }

    @Test
    fun `the settings rows edit a flow, calibrate and say the newest 500 stops are kept`() {
        val point = CalibrationPoint(1.2f, 150f, 36f, 60f, 7, CalibrationSource.Guided)
        val row = SteamCalibrationFlow(1.2f, 34f, listOf(point))
        show {
            androidx.compose.foundation.layout.Column {
                SteamFromMilkRows(
                    on = true, onToggle = {}, flows = listOf(row), exampleG = 142f, unit = "g", learn = false, onLearn = { taps += "learn $it" },
                    stops = 212, gate = RowGate.Open, learnGate = RowGate.Open, onEdit = { taps += "edit ${it.flowMlS}" }, onCalibrate = { taps += "calibrate" },
                )
            }
        }
        shown("1 point · 142 g steams for 34 s")
        shown("Kept on this device for this DE1. It keeps the newest 500; after that each new stop drops the oldest.")
        shown("212")
        compose.onNodeWithText("Edit").performClick()
        compose.onNodeWithText("Calibrate").performClick()
        assertEquals(listOf("edit 1.2", "calibrate"), taps)
    }

    @Test
    fun `on a remote Settings has just the two switches, set on the hub`() {
        val gate = RowGate(editable = false, unknown = true, note = "Set on Kitchen tablet")
        show {
            androidx.compose.foundation.layout.Column {
                SteamFromMilkRows(
                    on = true, onToggle = { taps += "on" }, flows = emptyList(), exampleG = null, unit = "g", learn = false, onLearn = { taps += "learn" },
                    stops = 0, gate = gate, learnGate = gate, onEdit = {}, onCalibrate = { taps += "calibrate" },
                )
            }
        }
        shown("Steam from milk weight")
        shown("Learn from my stops")
        gone("Add a flow")
        gone("Recorded stops")
        gone("0")
    }

    @Test
    fun `each point of a flow can be deleted`() {
        val row = SteamCalibrationFlow(1.2f, 34f, listOf(CalibrationPoint(1.2f, 150f, 36f, 60f, 7, CalibrationSource.Guided)))
        show { SteamPointsSheet(row, "g", "C", wide = true, onDelete = { taps += "delete $it" }, onClose = { taps += "done" }) }
        shown("150 g in 36 s")
        compose.onNodeWithText("Delete").performClick()
        compose.onNodeWithText("Done").performClick()
        assertEquals(listOf("delete 7", "done"), taps)
    }
}
