package coffee.crema.mqtt

import coffee.crema.core.MachineState
import coffee.crema.core.MqttCommand
import coffee.crema.core.MqttInbound
import coffee.crema.core.MqttMachine
import coffee.crema.core.MqttMemory
import coffee.crema.core.MqttMenus
import coffee.crema.core.MqttPinned
import coffee.crema.core.MqttReadiness
import coffee.crema.ui.coreJson
import java.security.SecureRandom
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * The real `de1-mqtt` bridges from Kotlin (#827): the requests encode as the
 * core reads them (the payload's bytes undecoded), and every answer decodes.
 */
class MqttCoreTest {
    private val settings = MqttShellSettings.DEFAULT_PUBLISH.copy(commands = true)
    private val machineId: String = coreJson.decodeFromString<String?>(
        coffee.crema.core.mqttMachineIdJson("""{"serial":"4242","bleAddress":null}"""),
    )!!

    private fun inputs(state: MachineState?) = mqttInputs(
        MqttFacts(
            nowMs = 1_000, connected = true, state = state, substate = null, firmwareUpdate = false,
            groupC = 92f, steamC = null, tankMm = null, tankMl = null, tankPct = null, timeToReady = null,
            profile = "Placeholder Profile", bean = null, recipe = null, scaleConnected = false, lastShot = null,
            descaleDue = null, filterDue = null, machineError = null,
            elapsedS = 0f, pressure = null, flow = null, weight = null,
        ),
    )

    private fun menus(profiles: List<MqttPinned> = emptyList(), recipes: List<MqttPinned> = emptyList()) = MqttMenus(profiles, recipes)

    private fun powerTopic(): String = MqttCore.subscriptions(settings, machineId).first { it.endsWith("power/set") }

    @Test fun `the connect set decodes`() {
        assertEquals("offline", MqttCore.will(settings, machineId).payload)
        assertTrue(MqttCore.online(settings, machineId).retain)
        assertTrue(MqttCore.subscriptions(settings, machineId).isNotEmpty())
        val machine = MqttMachine(cremaVersion = "0.0.0-test")
        val pinned = listOf(MqttPinned("p-1", "Placeholder Profile", custom = false))
        assertTrue(MqttCore.discovery(settings, machineId, machine, menus(pinned)).isNotEmpty())
        assertTrue(MqttCore.discoveryRemoval(settings, machineId).all { it.payload.isEmpty() })
        val out = MqttCore.publications(settings, machineId, MqttMemory(), inputs(MachineState.Idle))
        assertTrue(out.publications.isNotEmpty())
    }

    @Test fun `power ON on a sleeping DE1 runs the one-way wake`() {
        val answer = MqttCore.parse(settings, machineId, inputs(MachineState.Sleep), menus(), powerTopic(), "ON".toByteArray(), false)
        assertEquals(MqttCommand.WakeIfAsleep, assertIs<MqttInbound.Run>(answer).content.command)
    }

    @Test fun `a pinned profile is offered and picked by its name, and nothing else is`() {
        val pinned = listOf(MqttPinned("p-1", "Placeholder Profile", custom = false))
        val topic = powerTopic().replace("power/set", "profile/set")
        assertTrue(topic in MqttCore.subscriptions(settings, machineId))
        val select = MqttCore.discovery(settings, machineId, MqttMachine(cremaVersion = "0.0.0-test"), menus(pinned)).single { "profile_select" in it.topic }
        assertTrue("Placeholder Profile" in select.payload)
        fun ask(name: String) = MqttCore.parse(settings, machineId, inputs(MachineState.Idle), menus(pinned), topic, name.toByteArray(), false)
        assertEquals(MqttCommand.SelectProfile(coffee.crema.core.MqttCommandSelectProfileInner("p-1")), assertIs<MqttInbound.Run>(ask("Placeholder Profile")).content.command)
        assertIs<MqttInbound.Refused>(ask("Other Profile"))
    }

    @Test fun `a pinned recipe is offered and armed by its name, and its refusal is an event of its own`() {
        val mine = menus(recipes = listOf(MqttPinned("recipe:white", "Placeholder White", custom = true)))
        val topic = powerTopic().replace("power/set", "recipe/set")
        assertTrue(topic in MqttCore.subscriptions(settings, machineId))
        fun ask(name: String) = MqttCore.parse(settings, machineId, inputs(MachineState.Idle), mine, topic, name.toByteArray(), false)
        assertEquals(MqttCommand.ArmRecipe(coffee.crema.core.MqttCommandArmRecipeInner("recipe:white")), assertIs<MqttInbound.Run>(ask("Placeholder White")).content.command)
        assertEquals(2, assertIs<MqttInbound.Refused>(ask("Other Recipe")).content.publications.size)
        val said = MqttCore.refused(settings, machineId, topic, "Finish steaming first")
        assertTrue(said.any { it.topic.endsWith("event/recipe") && "recipe_refused" in it.payload && "Finish steaming first" in it.payload })
    }

    @Test fun `of a custom profile and a built-in with one name the custom one is picked`() {
        val both = listOf(MqttPinned("p-1", "Same Name", custom = false), MqttPinned("p-2", "Same Name", custom = true))
        val topic = powerTopic().replace("power/set", "profile/set")
        for (pinned in listOf(both, both.reversed())) {
            val answer = MqttCore.parse(settings, machineId, inputs(MachineState.Idle), menus(pinned), topic, "Same Name".toByteArray(), false)
            assertEquals(MqttCommand.SelectProfile(coffee.crema.core.MqttCommandSelectProfileInner("p-2")), assertIs<MqttInbound.Run>(answer).content.command)
        }
    }

    @Test fun `broken UTF-8 is refused, never repaired`() {
        val bytes = byteArrayOf('O'.code.toByte(), 0xff.toByte(), 'N'.code.toByte())
        assertIs<MqttInbound.Refused>(MqttCore.parse(settings, machineId, inputs(MachineState.Sleep), menus(), powerTopic(), bytes, false))
    }

    @Test fun `a payload past the cap is refused unread`() {
        val bytes = ByteArray(mqttLink.maxPayload.toInt() + 1) { ' '.code.toByte() }.also { it[0] = 'O'.code.toByte(); it[1] = 'N'.code.toByte() }
        assertIs<MqttInbound.Refused>(MqttCore.parse(settings, machineId, inputs(MachineState.Sleep), menus(), powerTopic(), bytes, false))
    }

    @Test fun `a retained command is never run`() {
        val answer = MqttCore.parse(settings, machineId, inputs(MachineState.Sleep), menus(), powerTopic(), "ON".toByteArray(), true)
        assertIs<MqttInbound.Ignored>(answer)
    }

    @Test fun `the shell's refusal becomes an event naming no payload`() {
        val event = MqttCore.refused(settings, machineId, powerTopic(), "Not while the DE1 is busy").single()
        assertTrue("Not while the DE1 is busy" in event.payload)
    }

    @Test fun `the readiness follows Brew's`() {
        assertEquals(MqttReadiness.Asleep, inputs(MachineState.Sleep).readiness)
        assertEquals(MqttReadiness.Brewing, inputs(MachineState.Espresso).readiness)
    }

    @Test fun `a generated password has the core's format`() {
        val password = generateBrokerPassword(SecureRandom())
        assertTrue(Regex("^[a-z0-9]{4}(-[a-z0-9]{4}){4}$").matches(password), password.length.toString())
    }

    @Test fun `settings the core refuses read as the defaults`() {
        val bad = MqttShellSettings(publish = settings.copy(baseTopic = "a/#"))
        assertEquals(MqttShellSettings.DEFAULT_PUBLISH, bad.checked().publish)
        assertEquals(settings, MqttShellSettings(publish = settings).checked().publish)
    }
}
