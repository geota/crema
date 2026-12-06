package coffee.crema.ui

import coffee.crema.core.ButtonAction
import coffee.crema.core.ButtonContext
import coffee.crema.core.ButtonKind
import coffee.crema.core.ButtonMapEntry
import coffee.crema.core.ScaleRole
import coffee.crema.ui.components.doseButtonsSub
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** The dose scale's own button map (#665 a4): the same list, entries keyed by
 *  role, so the cup and dose roles of one model never touch each other. */
class DoseScaleButtonsTest {

    @Test
    fun `a dose-role entry is its own, beside the cup role's`() {
        var map = emptyList<ButtonMapEntry>()
        map = map.withAction("Skale II", 1, false, ButtonContext.Any, ButtonAction.WakeSleep, ScaleRole.Dose)
        map = map.withAction("Skale II", 2, false, ButtonContext.Any, ButtonAction.StartStopShot)
        assertEquals(ButtonAction.WakeSleep, map.mainAction("Skale II", 1, role = ScaleRole.Dose))
        assertEquals(ButtonAction.Tare, map.mainAction("Skale II", 1), "the cup role keeps its default")
        assertEquals(ButtonAction.Nothing, map.mainAction("Skale II", 2, role = ScaleRole.Dose), "the dose role keeps its default")
        assertEquals(ButtonAction.StartStopShot, map.mainAction("Skale II", 2))
        assertEquals(ScaleRole.Dose, map.first().role)
    }

    @Test
    fun `cup-role entries are written as before`() {
        val e = emptyList<ButtonMapEntry>().withAction("Skale II", 1, false, ButtonContext.Any, ButtonAction.Nothing).single()
        assertEquals(ScaleRole.Cup, e.role)
    }

    @Test
    fun `reset clears only that role's entries`() {
        var map = emptyList<ButtonMapEntry>()
        map = map.withAction("Skale II", 1, false, ButtonContext.Any, ButtonAction.WakeSleep, ScaleRole.Dose)
        map = map.withAction("Skale II", 2, false, ButtonContext.Any, ButtonAction.StartStopShot)
        assertEquals(listOf(ScaleRole.Cup), map.resetModel("Skale II", ScaleRole.Dose).map { it.role })
        assertEquals(listOf(ScaleRole.Dose), map.resetModel("Skale II").map { it.role })
    }

    @Test
    fun `the dose role is never offered the shot's start or stop`() {
        val dose = scaleButtonActions(ScaleRole.Dose)
        assertTrue(ButtonAction.Tare in dose && ButtonAction.Nothing in dose)
        for (a in listOf(ButtonAction.StartStopShot, ButtonAction.StopRunning, ButtonAction.NextStep, ButtonAction.ScaleTimer)) {
            assertFalse(a in dose, "$a")
        }
        assertEquals(SCALE_BUTTON_ACTIONS, scaleButtonActions(ScaleRole.Cup))
    }

    @Test
    fun `the card's Buttons line says what the buttons do`() {
        assertEquals("Circle tares this scale. Start / stop shot isn't offered here.", doseButtonsSub(ButtonKind.CircleSquare))
        assertEquals(
            "Circle: Wake / sleep DE1 · Square: Tare. Start / stop shot isn't offered here.",
            doseButtonsSub(ButtonKind.CircleSquare, ButtonAction.WakeSleep, ButtonAction.Tare),
        )
    }
}
