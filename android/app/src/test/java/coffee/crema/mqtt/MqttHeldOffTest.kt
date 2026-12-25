package coffee.crema.mqtt

import kotlin.test.Test
import kotlin.test.assertEquals

/** A failed "off" is still off when the settings load again (#827, #1295's rule). */
class MqttHeldOffTest {
    private val on = MqttShellSettings(enabled = true, host = "broker.local", publish = MqttShellSettings.DEFAULT_PUBLISH.copy(commands = true))
    private val commandsOff = on.copy(publish = on.publish.copy(commands = false))

    @Test fun `a failed off reads as off until a save lands or it is turned on`() {
        val held = MqttHeldOff()
        assertEquals(on, held.over(on))
        held.noteSave(commandsOff, saved = false)
        assertEquals(commandsOff, held.over(on))
        held.noteSave(commandsOff.copy(enabled = false), saved = false)
        assertEquals(commandsOff.copy(enabled = false), held.over(on))
        // MQTT turned on again, unsaved: commands still held.
        held.noteSave(commandsOff, saved = false)
        assertEquals(commandsOff, held.over(on))
        held.noteSave(commandsOff, saved = true)
        assertEquals(on, held.over(on))
    }

    @Test fun `a saved off holds nothing back`() {
        val held = MqttHeldOff()
        held.noteSave(on.copy(enabled = false), saved = true)
        assertEquals(on, held.over(on))
    }
}
