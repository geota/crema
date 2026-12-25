package coffee.crema.mqtt

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The hero's words for each state of the link (#827). */
class MqttStatusLineTest {
    private val on = MqttShellSettings(enabled = true, host = "homeassistant.local", port = 8883, tls = true)

    private fun line(
        status: MqttLinkStatus = MqttLinkStatus.Off,
        s: MqttShellSettings = on,
        waiting: MqttWaiting? = null,
        last: MqttLastCommand? = null,
        lost: Boolean = false,
    ) = mqttStatusLine(s, status, waiting, last, lost, nowMs = 10_000) { "7:41" }

    @Test fun `it says where it is connected, what is there and the last command`() {
        val l = line(MqttLinkStatus.Connected(25), last = MqttLastCommand("power ON", 0, refused = false))
        assertEquals("Connected to homeassistant.local · TLS", l.title)
        assertEquals("25 entities in Home Assistant · last command 7:41 power ON", l.detail)
        assertEquals(MqttTone.Ok, l.tone)
        val plain = on.copy(tls = false, publish = on.publish.copy(discovery = false))
        assertEquals("plain topics, no discovery", line(MqttLinkStatus.Connected(0), plain).detail)
    }

    @Test fun `it counts down to a retry and names a wrong password`() {
        assertEquals("Can’t reach homeassistant.local:8883 · retrying in 4 s", line(MqttLinkStatus.Retrying(MqttRetryReason.Unreachable, 8, 13_100)).title)
        val wrong = line(MqttLinkStatus.Retrying(MqttRetryReason.WrongPassword, 2, 9_000))
        assertTrue(wrong.title.startsWith("Wrong username or password"))
        assertEquals("Trying again in 0 s.", wrong.detail)
    }

    @Test fun `it says what it waits for`() {
        assertEquals("Sign in again", line(waiting = MqttWaiting.Password, lost = true).title)
        assertEquals("Waiting for the DE1", line(waiting = MqttWaiting.De1).title)
        val other = line(waiting = MqttWaiting.TakenOver)
        assertEquals("Another Crema publishes this DE1", other.title)
        assertEquals("Connect this device to the DE1 to publish from here.", other.detail)
        assertEquals(MqttTone.Idle, other.tone)
        assertEquals("Not connected", line(MqttLinkStatus.Connected(25), on.copy(enabled = false)).title)
        assertNull(line(s = MqttShellSettings()).detail)
    }

    @Test fun `a certificate not trusted is never called connected`() {
        assertEquals("Certificate changed since you trusted it", line(MqttLinkStatus.Untrusted("broker.local", 8883, "AA", trusted = "BB")).title)
        assertEquals(MqttTone.Bad, line(MqttLinkStatus.Untrusted("broker.local", 8883, "AA", trusted = null)).tone)
    }
}
