package coffee.crema.ui

import coffee.crema.ble.ScaleBleManager
import kotlin.reflect.full.primaryConstructor
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * #880: MainUiState's fields move into groups, one PR per group. A moved
 * field reads as before through its same-named getter, so every screen sees
 * the same value; and the constructor stays clear of the JVM's argument
 * limit that #879 hit.
 */
class MainUiStateGroupsTest {

    @Test
    fun `the cup scale's getters read its group`() {
        val g = CupScaleUi(
            state = ScaleBleManager.State.READY,
            buttonPill = null,
            buttonPress = ScaleButtonPress(1, 7),
            reconnecting = true,
            companion = true,
            capabilities = null,
            batteryPercent = 64,
            name = "BOOKOO_SC 502158",
            model = "Bookoo",
            firmware = "1.4.1",
            serial = "502158",
        )
        val ui = MainUiState(cupScale = g)
        assertEquals(g.state, ui.scaleState)
        assertEquals(g.buttonPill, ui.scaleButtonPill)
        assertEquals(g.buttonPress, ui.scaleButtonPress)
        assertEquals(g.reconnecting, ui.scaleReconnecting)
        assertEquals(g.companion, ui.scaleCompanion)
        assertEquals(g.capabilities, ui.scaleCapabilities)
        assertEquals(g.batteryPercent, ui.scaleBatteryPercent)
        assertEquals(g.name, ui.scaleName)
        assertEquals(g.model, ui.scaleModel)
        assertEquals(g.firmware, ui.scaleFirmware)
        assertEquals(g.serial, ui.scaleSerial)
        // The defaults are the old fields' defaults.
        val d = MainUiState()
        assertEquals(ScaleBleManager.State.IDLE, d.scaleState)
        assertEquals(false, d.scaleReconnecting)
        assertEquals(null, d.scaleName)
    }

    @Test
    fun `display idle settings read their group without changing defaults`() {
        val defaults = MainUiState()
        assertEquals(30, defaults.screensaverAfterMin)
        assertEquals(null, defaults.screenOffAfterMin)
        assertEquals(true, defaults.wakeMachineWithSaver)
        val ui = MainUiState(displayIdle = DisplayIdleUi(137, 203, false))
        assertEquals(137, ui.screensaverAfterMin)
        assertEquals(203, ui.screenOffAfterMin)
        assertEquals(false, ui.wakeMachineWithSaver)
    }

    @Test
    fun `the constructor stays clear of the JVM's argument limit`() {
        val n = MainUiState::class.primaryConstructor!!.parameters.size
        // The generated copy and constructor take each parameter plus default
        // masks; #879 failed at 243. Group fields (#880) instead of adding.
        assertTrue(n <= 235, "MainUiState has $n constructor parameters: add a group (#880), not a field")
    }
}
