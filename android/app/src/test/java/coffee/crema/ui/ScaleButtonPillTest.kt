package coffee.crema.ui

import coffee.crema.core.ButtonAction
import coffee.crema.core.ButtonContext
import coffee.crema.core.ButtonKind
import coffee.crema.core.ButtonLayout
import coffee.crema.core.ButtonMapEntry
import coffee.crema.core.ButtonOutcome
import coffee.crema.core.ButtonOutcomeRefusedInner
import coffee.crema.core.ButtonRefusal
import coffee.crema.core.Event
import coffee.crema.core.EventScaleButtonActionInner
import coffee.crema.core.ScaleCapabilities
import coffee.crema.core.ScaleRole
import coffee.crema.ui.screens.showScaleButtonsSection
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * Scale buttons (#672), the shell's rules: which pill a press shows for each
 * outcome, the map's editing, and the Scale buttons section's visibility.
 * Pure JVM: no core.
 */
class ScaleButtonPillTest {

    private fun press(
        outcome: ButtonOutcome,
        message: String?,
        button: Int = 1,
        action: ButtonAction = ButtonAction.Tare,
        long: Boolean = false,
    ) = EventScaleButtonActionInner(
        role = ScaleRole.Cup,
        button = button.toUByte(),
        long = long,
        action = action,
        outcome = outcome,
        message = message,
    )

    private fun refused(reason: ButtonRefusal) = ButtonOutcome.Refused(ButtonOutcomeRefusedInner(reason))

    private fun pill(
        a: EventScaleButtonActionInner,
        model: String? = "Skale II",
        kind: ButtonKind? = ButtonKind.CircleSquare,
        feedbackOn: Boolean = true,
        saverVisible: Boolean = false,
        nudged: Collection<String> = emptyList(),
    ) = scaleButtonPill(a, model, kind, feedbackOn, saverVisible, nudged, seq = 1)

    @Test
    fun `remotes hear only of a press that changed the machine`() {
        val told = ButtonAction.entries.filter { tellsRemotes(press(ButtonOutcome.Done, "Words", action = it)) }
        assertEquals(listOf(ButtonAction.StartStopShot, ButtonAction.StopRunning, ButtonAction.WakeSleep), told)
        assertFalse(tellsRemotes(press(refused(ButtonRefusal.NotIdle), "Not now", action = ButtonAction.StartStopShot)))
        assertFalse(tellsRemotes(press(ButtonOutcome.Unmapped, "Square does nothing yet", action = ButtonAction.Nothing)))
    }

    @Test
    fun `a done press shows the core's sentence for 2_5 s`() {
        val p = pill(press(ButtonOutcome.Done, "Tared"))!!
        assertEquals("Tared", p.title)
        assertEquals("circle button", p.detail)
        assertEquals(ScaleButtonPillTone.Done, p.tone)
        assertNull(p.action)
        assertEquals(2_500L, p.durationMs)
    }

    @Test
    fun `a refused press shows why, and asleep offers Wake for 6 s`() {
        val midShot = pill(press(refused(ButtonRefusal.MidShot), "Can’t tare while a shot pours"))!!
        assertEquals(ScaleButtonPillTone.Refused, midShot.tone)
        assertNull(midShot.action)
        val asleep = pill(press(refused(ButtonRefusal.Asleep), "The DE1 is asleep", button = 2, action = ButtonAction.StartStopShot))!!
        assertEquals("The DE1 is asleep", asleep.title)
        assertEquals("square button", asleep.detail)
        assertEquals(ScaleButtonPillAction.Wake, asleep.action)
        assertEquals(6_000L, asleep.durationMs)
    }

    @Test
    fun `an unmapped press offers Set up once per model`() {
        val first = pill(press(ButtonOutcome.Unmapped, "Square does nothing yet", button = 2, action = ButtonAction.Nothing))!!
        assertEquals(ScaleButtonPillTone.Unmapped, first.tone)
        assertEquals(ScaleButtonPillAction.SetUp, first.action)
        assertEquals("Skale II", first.model)
        val again = pill(
            press(ButtonOutcome.Unmapped, "Square does nothing yet", button = 2, action = ButtonAction.Nothing),
            nudged = listOf("Skale II"),
        )!!
        assertNull(again.action, "only the first unmapped press per model offers Set up")
        assertEquals("Square does nothing yet", again.title)
        val otherModel = pill(
            press(ButtonOutcome.Unmapped, "[] does nothing yet", button = 2, action = ButtonAction.Nothing),
            model = "Decent Scale", kind = ButtonKind.OSquare, nudged = listOf("Skale II"),
        )!!
        assertEquals(ScaleButtonPillAction.SetUp, otherModel.action)
        assertEquals("[] button", otherModel.detail)
    }

    @Test
    fun `no message, the screensaver or the feedback switch off show nothing`() {
        assertNull(pill(press(ButtonOutcome.Done, null, action = ButtonAction.Nothing)), "a stored Nothing says nothing")
        assertNull(pill(press(ButtonOutcome.Done, "Tared"), saverVisible = true), "no pill on the screensaver")
        assertNull(pill(press(ButtonOutcome.Done, "Tared"), feedbackOn = false), "Show what a press did: off")
    }

    @Test
    fun `a long press names itself`() {
        val p = pill(press(ButtonOutcome.Done, "Waking the DE1", action = ButtonAction.WakeSleep, long = true), kind = ButtonKind.OSquare)!!
        assertEquals("O long press", p.detail)
    }

    @Test
    fun `the core's kind-tagged outcome decodes`() {
        fun decode(outcome: String) = coreJson.decodeFromString(
            Event.serializer(),
            """{"type":"ScaleButtonAction","content":{"role":"cup","button":2,"long":false,"action":"startStopShot","outcome":$outcome,"message":"m"}}""",
        ) as Event.ScaleButtonAction
        assertEquals(ButtonOutcome.Done, decode("""{"kind":"Done"}""").content.outcome)
        assertEquals(ButtonOutcome.Unmapped, decode("""{"kind":"Unmapped"}""").content.outcome)
        assertEquals(refused(ButtonRefusal.Asleep), decode("""{"kind":"Refused","details":{"reason":{"kind":"Asleep"}}}""").content.outcome)
    }

    // ── The map ──────────────────────────────────────────────────────────────

    @Test
    fun `defaults are tare and nothing, and an edit replaces its key only`() {
        var map = emptyList<ButtonMapEntry>()
        assertEquals(ButtonAction.Tare, map.mainAction("Skale II", 1))
        assertEquals(ButtonAction.Nothing, map.mainAction("Skale II", 2))
        assertEquals(ButtonAction.Nothing, map.mainAction("Skale II", 1, long = true))
        map = map.withAction("Skale II", 2, false, ButtonContext.Any, ButtonAction.StartStopShot)
        map = map.withAction("Skale II", 2, false, ButtonContext.Manual, ButtonAction.NextStep)
        map = map.withAction("Skale II", 2, false, ButtonContext.Any, ButtonAction.StopRunning)
        map = map.withAction("Decent Scale", 2, false, ButtonContext.Any, ButtonAction.ScaleTimer)
        assertEquals(3, map.size)
        assertEquals(ButtonAction.StopRunning, map.mainAction("Skale II", 2))
        assertEquals(ButtonAction.NextStep, map.storedAction("Skale II", 2, false, ButtonContext.Manual))
        // "Same as above" removes the recipe override.
        map = map.withAction("Skale II", 2, false, ButtonContext.Manual, null)
        assertNull(map.storedAction("Skale II", 2, false, ButtonContext.Manual))
        // Reset to defaults clears this model only.
        map = map.resetModel("Skale II")
        assertEquals(listOf("Decent Scale"), map.map { it.model })
    }

    @Test
    fun `the core's JSON writes every key field`() {
        val json = scaleButtonsJson(listOf(ButtonMapEntry(model = "Skale II", button = 2u.toUByte(), action = ButtonAction.Tare)))
        assertEquals("""[{"model":"Skale II","role":"cup","button":2,"long":false,"context":"any","action":"tare"}]""", json)
    }

    // ── The section ──────────────────────────────────────────────────────────

    private fun caps(buttons: ButtonLayout?) = ScaleCapabilities(
        reports_flow = false, reports_timer = false, flow_smoothing = false, anti_mistouch = false,
        auto_stop = false, auto_stop_targets = emptyList(), auto_stop_modes = emptyList(), modes = emptyList(),
        can_lcd = false, can_power_off = false, can_beep = false, can_set_unit_grams = false, can_toggle_unit = false, can_choose_unit = false,
        buttons = buttons,
    )

    @Test
    fun `the section shows from the capabilities, never the model`() {
        assertFalse(showScaleButtonsSection(caps(null), "Skale II"), "no buttons: hidden, even for a Skale")
        assertFalse(showScaleButtonsSection(null, "Skale II"))
        assertTrue(showScaleButtonsSection(caps(ButtonLayout(ButtonKind.OSquare, long_press = false)), "Decent Scale"))
        assertTrue(showScaleButtonsSection(caps(ButtonLayout(ButtonKind.CircleSquare, long_press = false)), "Any name"))
    }
}
