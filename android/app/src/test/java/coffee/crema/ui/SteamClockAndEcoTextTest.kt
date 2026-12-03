package coffee.crema.ui

import coffee.crema.core.CremaBridge
import coffee.crema.core.MachineState
import coffee.crema.core.NotificationSource
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * #655: the Brew mode clock's steam branch reads the core's count of flowing
 * steam, so warm-up and the puff hold it, and hot water / flush keep the wall
 * clock. The "Steam eco" settings text says what eco mode does, from the
 * core's delay and temperature.
 */
class SteamClockAndEcoTextTest {

    private fun state(bridge: CremaBridge, machine: Int, sub: Int, atMs: Long) {
        bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(machine.toByte(), sub.toByte()), atMs.toULong())
    }

    @Test
    fun `the steam clock counts only the flowing substates`() {
        val bridge = CremaBridge()
        // Steam (5): Heating (1) from 0 s, Steaming (7) from 3 s, Puffing (20) from 23 s.
        state(bridge, 5, 1, 0)
        assertEquals(0L, modeClockMs(MachineState.Steam, 0, 3_000, bridge), "warm-up holds at 0")
        state(bridge, 5, 7, 3_000)
        assertEquals(10_000L, modeClockMs(MachineState.Steam, 0, 13_000, bridge), "steaming counts")
        state(bridge, 5, 20, 23_000)
        assertEquals(20_000L, modeClockMs(MachineState.Steam, 0, 27_000, bridge), "the puff holds")
    }

    @Test
    fun `steam with no core session reads 0, and the other modes keep the wall clock`() {
        val bridge = CremaBridge()
        assertEquals(0L, modeClockMs(MachineState.Steam, 1_000, 5_000, bridge))
        assertEquals(4_000L, modeClockMs(MachineState.HotWater, 1_000, 5_000, bridge))
        assertEquals(4_000L, modeClockMs(MachineState.HotWaterRinse, 1_000, 5_000, bridge))
    }

    @Test
    fun `the eco text gives the core's delay and idle temperature in the user's unit`() {
        assertEquals(
            "After 10 minutes without steaming, the steam heater idles at 136 °C to save power. " +
                "Steaming or using Crema brings it back to your steam temperature.",
            steamEcoSub("C"),
        )
        assertTrue(steamEcoSub("F").contains("idles at 277 °F to save power"))
    }
}
