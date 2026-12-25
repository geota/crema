package coffee.crema.mqtt

import coffee.crema.core.CremaBridge
import coffee.crema.core.HeadlessOutcome
import coffee.crema.core.IdleSleepInput
import coffee.crema.core.IdleSleepInputConfigureInner
import coffee.crema.core.IdleSleepInputLinkInner
import coffee.crema.core.NotificationSource
import coffee.crema.ui.idleSleepInputJson
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** The hub's wake on the real core (#827): unattended, so the DE1 is put back to sleep. */
class MqttPowerBridgeTest {
    private val minute = 60_000L

    @Test fun `a hub's wake sleeps after the cap even with Sleep after set to Never`() {
        CremaBridge().use { bridge ->
            fun idle(input: IdleSleepInput, at: Long) = bridge.idleSleep(idleSleepInputJson(input), at.toULong())
            fun state(byte: Int, at: Long) = bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(byte.toByte(), 0), at.toULong())
            idle(IdleSleepInput.Configure(IdleSleepInputConfigureInner(minutes = 0u)), 0)
            idle(IdleSleepInput.Link(IdleSleepInputLinkInner(ready = true)), 0)
            state(0, 10)
            val at = 30 * minute
            val asked = MqttPowerBridge(bridge) {}.wake(at)
            assertEquals(HeadlessOutcome.SENT, asked.outcome)
            // Withdrawn once written, as MqttPower does: the cap stays.
            asked.intent?.let(bridge::cancelPower)
            state(2, at + 100)
            assertFalse("IdleSleepRequested" in idle(IdleSleepInput.Tick, at + 1_000))
            assertFalse("IdleSleepRequested" in idle(IdleSleepInput.Tick, at + 119 * minute))
            assertTrue("IdleSleepRequested" in idle(IdleSleepInput.Tick, at + 121 * minute))
        }
    }
}
