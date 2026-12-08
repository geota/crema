package coffee.crema.ui.components

import coffee.crema.core.CalTarget
import coffee.crema.core.ConfirmAction
import coffee.crema.core.ConfirmLevel
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The confirm adapter (#602, #680): an action's gate comes from the core's table. */
class ConfirmGateTest {
    @Test
    fun onlyATypedLevelAsksForAWord() {
        assertEquals("ERASE", ConfirmLevel.Typed("ERASE").typedWord())
        assertNull(ConfirmLevel.Ask.typedWord())
        assertNull(ConfirmLevel.None.typedWord())
        assertNull(ConfirmLevel.Undo.typedWord())
    }

    @Test
    fun replaceAndEraseAllAskForTheCoresWordExactly() {
        for (action in listOf(ConfirmAction.RestoreReplace, ConfirmAction.EraseAll)) {
            val gate = confirmGate(action)
            assertEquals(ConfirmLevel.Typed("ERASE"), gate.level, "$action")
            assertTrue(gate.danger, "$action")
            assertFalse(typedMatches(gate, ""), "$action")
            assertFalse(typedMatches(gate, "erase"), "$action")
            assertFalse(typedMatches(gate, "ERAS"), "$action")
            assertTrue(typedMatches(gate, " ERASE "), "$action")
        }
    }

    @Test
    fun aDeliberateInputMatchesInAnyCaseWithoutDanger() {
        val flow = confirmGate(ConfirmAction.SetFlowDefault)
        assertFalse(flow.danger)
        assertTrue(typedMatches(flow, " FLOW "))
        assertFalse(typedMatches(flow, "flo"))
        val pressure = confirmGate(ConfirmAction.CalibrateSensor(CalTarget.Pressure))
        assertEquals(ConfirmLevel.Typed("pressure"), pressure.level)
        assertTrue(typedMatches(pressure, "Pressure"))
        assertTrue(typedMatches(confirmGate(ConfirmAction.FirmwareUpdate), "update"))
    }

    @Test
    fun aMainsValueIsTypedBackExactlyAndOnlyTheVoltageIsDestructive() {
        val volts = confirmGate(ConfirmAction.SetMainsVoltage(230u))
        assertTrue(volts.danger)
        assertTrue(typedMatches(volts, "230"))
        assertFalse(typedMatches(volts, "120"))
        val hz = confirmGate(ConfirmAction.SetMainsFrequency(60u))
        assertFalse(hz.danger)
        assertTrue(typedMatches(hz, "60"))
    }

    @Test
    fun aDeleteIsADestructiveYesWithNothingToType() {
        val gate = confirmGate(ConfirmAction.DeleteBag)
        assertEquals(ConfirmLevel.Ask, gate.level)
        assertTrue(gate.danger)
        assertTrue(typedMatches(gate, ""))
        assertEquals(ConfirmLevel.Undo, confirmGate(ConfirmAction.HideBuiltinProfile).level)
        // Discarding edits loses nothing saved: a plain yes (owner, #602).
        assertFalse(confirmGate(ConfirmAction.DiscardChanges).danger)
    }
}
