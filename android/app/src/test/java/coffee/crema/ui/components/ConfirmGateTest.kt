package coffee.crema.ui.components

import coffee.crema.core.ConfirmLevel
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The confirm adapter (#602, #608): a core level picks the gate. */
class ConfirmGateTest {
    @Test
    fun onlyATypedLevelAsksForAWord() {
        assertEquals("ERASE", ConfirmLevel.Typed("ERASE").typedWord())
        assertNull(ConfirmLevel.Ask.typedWord())
        assertNull(ConfirmLevel.None.typedWord())
        assertEquals("ERASE", ConfirmGates.EraseAll.typedWord())
        assertEquals("flow", ConfirmGates.FlowCalibration.typedWord())
    }

    @Test
    fun theConfirmArmsOnlyOnceTheExactWordIsTyped() {
        assertFalse(confirmArmed(armed = true, requireTyped = "ERASE", typed = ""))
        assertFalse(confirmArmed(armed = true, requireTyped = "ERASE", typed = "erase"))
        assertFalse(confirmArmed(armed = true, requireTyped = "ERASE", typed = "ERAS"))
        assertTrue(confirmArmed(armed = true, requireTyped = "ERASE", typed = "ERASE"))
        assertTrue(confirmArmed(armed = true, requireTyped = "ERASE", typed = " ERASE "))
        assertFalse(confirmArmed(armed = false, requireTyped = "ERASE", typed = "ERASE"))
        assertTrue(confirmArmed(armed = true, requireTyped = null, typed = ""))
    }
}
