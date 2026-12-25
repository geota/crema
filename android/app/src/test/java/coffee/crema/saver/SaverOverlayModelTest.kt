package coffee.crema.saver

import coffee.crema.ble.De1BleManager
import coffee.crema.core.Bean
import coffee.crema.core.MachineState
import coffee.crema.core.SaverFreshness
import coffee.crema.core.SaverLine
import coffee.crema.core.SaverSnapshot
import coffee.crema.core.SaverTone
import coffee.crema.core.SubState
import coffee.crema.core.TimeToReadyView
import coffee.crema.core.TtrStatus
import coffee.crema.ui.LastShot
import coffee.crema.ui.MainUiState
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

class SaverOverlayModelTest {
    @Test fun `disconnected and connecting snapshots do not show stale machine telemetry`() {
        val stale = MainUiState(
            bleState = De1BleManager.State.DISCONNECTED,
            machineStateName = MachineState.Sleep,
            machineError = "old readout",
            de1Device = coffee.crema.ui.De1DeviceUi(waterRefillThresholdMm = 20f),
        )
        val offline = stale.saverSnapshot(1f)
        assertFalse(offline.connected)
        assertNull(offline.state)
        assertNull(offline.tankDepthMm)
        assertEquals(listOf(SaverLine("Disconnected", SaverTone.Normal)), saverMachineLines(offline, null))
        val connecting = stale.copy(bleState = De1BleManager.State.DISCOVERING).saverSnapshot(1f)
        assertTrue(connecting.connected)
        assertNull(connecting.machineError)
        assertEquals(listOf(SaverLine("Connecting…", SaverTone.Normal)), saverMachineLines(connecting, null))
    }

    @Test fun `sleep copy reflects existing wake preference through SS1`() {
        val asleep = MainUiState(bleState = De1BleManager.State.READY, machineStateName = MachineState.Sleep)
        assertEquals("Asleep · tap to wake", saverMachineLines(asleep.saverSnapshot(null), null).single().text)
        assertEquals("Asleep", saverMachineLines(asleep.copy(displayIdle = asleep.displayIdle.copy(wakeMachineWithSaver = false)).saverSnapshot(null), null).single().text)
    }

    @Test fun `real heating receipt and refill reading go through shared warning ordering`() {
        val snapshot = SaverSnapshot(
            connected = true, state = MachineState.Idle, substate = SubState.Heating,
            wakeWithSaver = true, readyTime = "7:42", tankDepthMm = 1f, refillThresholdMm = 10f,
        )
        val lines = saverMachineLines(snapshot, TimeToReadyView(status = TtrStatus.Estimating, secs = 120u, priorRows = 3u))
        assertEquals(SaverLine("Heating · ready about 7:42", SaverTone.Warm), lines.first())
        assertEquals(SaverLine("Water low · refill", SaverTone.Warning), lines.last())
    }

    @Test fun `bean freshness and known dose use core copy, missing bag stays hidden`() {
        val bag = Bean(id = "bean:sample", name = "Sample bag", frozenOn = "2026-01-01", bagSize = 200f, remaining = 90f, metadata = kotlinx.serialization.json.JsonNull, createdAt = 0L, updatedAt = 0L)
        val now = 1_767_225_600_000L
        val line = assertNotNull(saverBeanLine(bag, 18f, now))
        assertEquals(SaverFreshness.Frozen, line.freshness)
        assertTrue(line.text.startsWith("Sample bag"))
        assertEquals("≈ 5 shots left", line.shotsLeft)
        assertNull(assertNotNull(saverBeanLine(bag, null, now)).shotsLeft)
        assertNull(saverBeanLine(null, 18f, now))
    }

    @Test fun `last shot omits absent readings and no-shot sentinel`() {
        val shot = LastShot(31_000L, null, null, null, completedAtMs = 1_767_225_600_000L)
        val text = assertNotNull(shot.saverText("g"))
        assertTrue(text.startsWith("Last shot "))
        assertTrue(text.endsWith(" · 31 s"))
        assertFalse(text.contains(" g"))
        assertNull(shot.copy(completedAtMs = 0).saverText("g"))
    }
}
