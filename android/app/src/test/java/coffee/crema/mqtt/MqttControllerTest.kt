package coffee.crema.mqtt

import coffee.crema.core.HeadlessOutcome
import coffee.crema.core.HeadlessResult
import coffee.crema.core.MqttCommand
import coffee.crema.core.MqttInbound
import coffee.crema.core.MqttInboundRunInner
import coffee.crema.core.MqttInputs
import coffee.crema.core.MqttMachine
import coffee.crema.core.MqttMemory
import coffee.crema.core.MqttPinnedProfile
import coffee.crema.core.MqttPublished
import coffee.crema.core.MqttReadiness
import coffee.crema.core.MqttSettings
import coffee.crema.core.Publication
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The controller (#827): it waits for what it lacks, binds the link to the
 * connected DE1, refuses a command for another DE1, stops on a remote, and
 * never puts the password in a log line, a status or a published message.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class MqttControllerTest {
    private val password = "pw-placeholder-7f3k"

    private class Settings(var value: MqttShellSettings) : MqttShellSettingsStore {
        override suspend fun load() = value

        override suspend fun save(settings: MqttShellSettings): Boolean {
            value = settings
            return true
        }

        override suspend fun erase(): Boolean {
            value = MqttShellSettings()
            return true
        }
    }

    private class Secrets(var value: MqttSecret) : MqttSecretStore {
        override suspend fun load() = value

        override suspend fun save(secret: MqttSecret): Boolean {
            value = secret
            return true
        }

        override suspend fun erase(): Boolean {
            value = MqttSecret()
            return true
        }
    }

    private class Port : MqttSessionPort {
        var holds = true
        var id: String? = "de1-a"
        val lines = mutableListOf<String>()
        val picks = mutableListOf<String>()

        override fun holdsDe1() = holds

        override fun machineId() = id

        override fun inputs(nowMs: Long, bound: Boolean) = MqttInputs(
            nowMs = nowMs, connected = bound, readiness = if (bound) MqttReadiness.Ready else MqttReadiness.NotConnected,
            firmwareUpdate = false, scaleConnected = false,
        )

        override fun pinned() = listOf(MqttPinnedProfile("p-1", "Placeholder Profile"))

        override fun machine() = MqttMachine(cremaVersion = "test")

        override suspend fun pickProfile(id: String): String? {
            picks += id
            return null
        }

        override fun log(line: String) {
            lines += line
        }
    }

    private class Core : MqttCoreBridges() {
        var answer: MqttInbound = MqttInbound.Run(MqttInboundRunInner(MqttCommand.WakeIfAsleep))
        private fun p(topic: String, payload: String = "x") = Publication(topic, payload, retain = true, qos = 1u)
        override fun will(settings: MqttSettings, machineId: String) = p("$machineId/will", "offline")
        override fun online(settings: MqttSettings, machineId: String) = p("$machineId/online", "online")
        override fun subscriptions(settings: MqttSettings, machineId: String) = listOf("$machineId/power/set")
        override fun discovery(settings: MqttSettings, machineId: String, machine: MqttMachine, pinned: List<MqttPinnedProfile>) = listOf(p("$machineId/config"))
        override fun discoveryRemoval(settings: MqttSettings, machineId: String) = listOf(p("$machineId/config", ""))
        override fun publications(settings: MqttSettings, machineId: String, memory: MqttMemory, inputs: MqttInputs) =
            MqttPublished(listOf(p("$machineId/state", "{\"connected\":${inputs.connected}}")), memory)
        override fun parse(settings: MqttSettings, machineId: String, inputs: MqttInputs, pinned: List<MqttPinnedProfile>, topic: String, payload: ByteArray, retained: Boolean) = answer
        override fun refused(settings: MqttSettings, machineId: String, topic: String, reason: String) = p("$machineId/event", reason)
        override fun check(settings: MqttSettings): String? = null
    }

    private class Client(val events: MqttClientEvents, val options: MqttClientOptions) : MqttClientPort {
        val published = mutableListOf<Publication>()
        override suspend fun connect() {}
        override fun publish(publication: Publication) { published += publication }
        override fun subscribe(topics: List<String>) {}
        override suspend fun disconnect() {}
        override fun close() {}
    }

    private class PowerCore : MqttPowerCore {
        var wakes = 0
        override fun wake(nowMs: Long): HeadlessResult = HeadlessResult(HeadlessOutcome.SENT, 1u, "wake").also { wakes++ }
        override fun askSleep(nowMs: Long) = HeadlessResult(HeadlessOutcome.SENT, 2u, "ask")
        override fun admitSleep(intent: UInt, token: String, nowMs: Long) = HeadlessResult(HeadlessOutcome.SENT, intent, "sleep")
        override fun acceptSleep(token: String, nowMs: Long) = true
        override fun cancel(intent: UInt) {}
    }

    private inner class Rig(scope: TestScope, settings: MqttShellSettings) {
        val port = Port()
        val core = Core()
        val power = PowerCore()
        val clients = mutableListOf<Client>()
        val written = mutableListOf<String>()
        val settingsStore = Settings(settings)
        val secrets = Secrets(MqttSecret(password = password))
        val controller = MqttController(
            scope = scope.backgroundScope,
            dispatcher = StandardTestDispatcher(scope.testScheduler),
            port = port,
            power = MqttPower(
                power,
                deliver = { out, guard, settle -> val ok = guard(); if (ok) written += out; settle(ok) },
                apply = {},
                latestState = { 0x00 },
                now = { 0L },
            ),
            settingsStore = settingsStore,
            secretStore = secrets,
            connector = { o, e -> Client(e, o).also { clients += it } },
            core = core,
            now = { scope.testScheduler.currentTime },
        )
    }

    private val on = MqttShellSettings(enabled = true, host = "broker.local", publish = MqttShellSettings.DEFAULT_PUBLISH.copy(commands = true))

    @Test fun `it connects with the password, under the connected DE1's id`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        val c = r.clients.single()
        assertEquals("crema", c.options.username)
        assertEquals(password, c.options.password)
        assertEquals("crema-de1-a", c.options.clientId)
        assertNull(r.controller.waiting.value)
    }

    @Test fun `it waits for an address, a password and a DE1`() = runTest {
        val r = Rig(this, on.copy(host = ""))
        r.controller.start()
        runCurrent()
        assertEquals(MqttWaiting.Address, r.controller.waiting.value)
        r.controller.update { it.copy(host = "broker.local") }
        runCurrent()
        assertEquals(1, r.clients.size)
        assertNull(r.controller.waiting.value)
        val r2 = Rig(this, on)
        r2.secrets.value = MqttSecret()
        r2.controller.start()
        runCurrent()
        assertEquals(MqttWaiting.Password, r2.controller.waiting.value)
        assertTrue(r2.clients.isEmpty())
        val r3 = Rig(this, on)
        r3.port.id = null
        r3.controller.start()
        runCurrent()
        assertEquals(MqttWaiting.De1, r3.controller.waiting.value)
    }

    @Test fun `a command for a DE1 no longer connected is refused, and the link moves to the new one`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        r.port.id = "de1-b"
        r.clients.single().events.onMessage("de1-a/power/set", "ON".toByteArray(), retained = false)
        runCurrent()
        assertEquals(0, r.power.wakes)
        assertEquals("The DE1 isn't connected", r.clients.single().published.last().payload)
        advanceTimeBy(mqttLink.idPollMs.toLong() + 1)
        runCurrent()
        assertEquals("crema-de1-b", r.clients.last().options.clientId)
    }

    @Test fun `a wake from the hub goes out while everything holds`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        r.clients.single().events.onMessage("de1-a/power/set", "ON".toByteArray(), retained = false)
        runCurrent()
        assertEquals(listOf("wake"), r.written)
        assertFalse(r.controller.link.lastCommand.value!!.refused)
    }

    @Test fun `a profile pick goes to the session's remote-pick path`() = runTest {
        val r = Rig(this, on)
        r.core.answer = MqttInbound.Run(MqttInboundRunInner(MqttCommand.SelectProfile(coffee.crema.core.MqttCommandSelectProfileInner("p-1"))))
        r.controller.start()
        runCurrent()
        r.clients.single().events.onMessage("de1-a/profile/set", "Placeholder Profile".toByteArray(), retained = false)
        runCurrent()
        assertEquals(listOf("p-1"), r.port.picks)
    }

    @Test fun `on a remote it stops`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        r.port.holds = false
        advanceTimeBy(mqttLink.idPollMs.toLong() + 1)
        runCurrent()
        assertEquals(MqttWaiting.Remote, r.controller.waiting.value)
        assertEquals(MqttLinkStatus.Off, r.controller.link.status.value)
    }

    @Test fun `erase all data turns it off and keeps nothing`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        assertEquals(emptyList(), r.controller.eraseStored())
        assertEquals(MqttShellSettings(), r.settingsStore.value)
        assertNull(r.secrets.value.password)
        assertEquals(MqttLinkStatus.Off, r.controller.link.status.value)
    }

    @Test fun `the password is in no log line, status or published message`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        val c = r.clients.single()
        c.events.onMessage("de1-a/power/set", "ON".toByteArray(), retained = false)
        runCurrent()
        c.events.onLost()
        advanceTimeBy(5_000)
        runCurrent()
        r.controller.update(remove = true) { it.copy(enabled = false) }
        runCurrent()
        val seen = r.port.lines + r.clients.flatMap { cl -> cl.published.map { "${it.topic} ${it.payload}" } + cl.options.toString() } +
            r.controller.link.status.value.toString() + r.controller.link.lastCommand.value.toString() + r.secrets.value.toString()
        assertTrue(seen.isNotEmpty())
        for (line in seen) assertFalse(password in line, line)
    }
}
