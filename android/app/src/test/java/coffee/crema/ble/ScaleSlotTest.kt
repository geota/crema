package coffee.crema.ble

import coffee.crema.core.CremaBridge
import coffee.crema.core.NotificationSource
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * A scale reaches only the core slot its manager was made for (#665): the
 * dose scale's identify, characteristics and notifications are the dose
 * slot's, and the cup scale's stay the cup slot's.
 */
class ScaleSlotTest {

    @Test
    fun `the dose slot connects the core's dose scale and leaves the cup scale alone`() {
        val bridge = CremaBridge()
        assertEquals("Bookoo", ScaleSlot.DOSE.connect(bridge, "BOOKOO_SC", emptyList()))
        assertNotNull(ScaleSlot.DOSE.uuids(bridge))
        assertTrue("Bookoo" in bridge.doseFollow(), bridge.doseFollow())
        assertNull(bridge.scaleUuids(), "the cup slot is untouched")
        // Its disconnect returns the core's output (the follow goes Stale).
        assertNotNull(ScaleSlot.DOSE.disconnect(bridge))
        assertTrue("Stale" in bridge.doseFollow(), bridge.doseFollow())
    }

    @Test
    fun `the cup slot is the cup scale's, as before`() {
        val bridge = CremaBridge()
        assertEquals("Bookoo", ScaleSlot.CUP.connect(bridge, "BOOKOO_SC", emptyList()))
        assertNotNull(bridge.scaleUuids())
        assertNull(bridge.doseScaleUuids(), "the dose slot is untouched")
        assertNull(ScaleSlot.CUP.disconnect(bridge))
    }

    @Test
    fun `each slot feeds its own notification sources`() {
        assertEquals(
            listOf(NotificationSource.DOSE_SCALE_WEIGHT, NotificationSource.DOSE_SCALE_COMMAND, NotificationSource.DOSE_SCALE_BUTTON, NotificationSource.DOSE_SCALE_BATTERY),
            ScaleSlot.DOSE.let { listOf(it.weightSource, it.commandSource, it.buttonSource, it.batterySource) },
        )
        assertEquals(
            listOf(NotificationSource.SCALE_WEIGHT, NotificationSource.SCALE_COMMAND, NotificationSource.SCALE_BUTTON, NotificationSource.SCALE_BATTERY),
            ScaleSlot.CUP.let { listOf(it.weightSource, it.commandSource, it.buttonSource, it.batterySource) },
        )
    }
}
