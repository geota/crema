package coffee.crema.mqtt

import coffee.crema.core.MqttCommand
import coffee.crema.core.MqttInbound
import coffee.crema.core.MqttInboundRefusedInner
import coffee.crema.core.MqttInboundRunInner
import coffee.crema.core.MqttInputs
import coffee.crema.core.MqttMachine
import coffee.crema.core.MqttMemory
import coffee.crema.core.MqttMenus
import coffee.crema.core.MqttPublished
import coffee.crema.core.MqttReadiness
import coffee.crema.core.MqttSettings
import coffee.crema.core.Publication
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The broker link (#827) against a fake client and fake core bridges: the
 * size check before the bridge, the retained flag passed on, the authority
 * a command carries (its broker session, commands on), and the retry.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class MqttLinkTest {
    private val settings = MqttShellSettings.DEFAULT_PUBLISH.copy(commands = true)

    private class FakeClient(val events: MqttClientEvents, var fail: MqttFailure? = null) : MqttClientPort {
        val published = mutableListOf<Publication>()
        val subscribed = mutableListOf<String>()
        var closed = false
        var disconnected = false

        override suspend fun connect() {
            fail?.let { throw MqttConnectException(it) }
        }

        override fun publish(publication: Publication) {
            published += publication
        }

        override fun subscribe(topics: List<String>) {
            subscribed += topics
        }

        override suspend fun disconnect() {
            disconnected = true
        }

        override fun close() {
            closed = true
        }
    }

    /** The core's answers, without the bridge: what the link hands it is recorded. */
    private class FakeCore : MqttCoreBridges() {
        val parsed = mutableListOf<Pair<ByteArray, Boolean>>()
        var answer: MqttInbound = MqttInbound.Run(MqttInboundRunInner(MqttCommand.WakeIfAsleep))
        val refusals = mutableListOf<String>()

        private fun p(topic: String, payload: String = "x") = Publication(topic, payload, retain = true, qos = 1u)

        override fun will(settings: MqttSettings, machineId: String) = p("will", "offline")

        override fun online(settings: MqttSettings, machineId: String) = p("online", "online")

        override fun subscriptions(settings: MqttSettings, machineId: String) = listOf("crema/$machineId/power/set")

        override fun discovery(settings: MqttSettings, machineId: String, machine: MqttMachine, pinned: MqttMenus) =
            listOf(p("config-1"), p("config-2"))

        override fun discoveryRemoval(settings: MqttSettings, machineId: String) = listOf(p("config-1", ""))

        override fun publications(settings: MqttSettings, machineId: String, memory: MqttMemory, inputs: MqttInputs) =
            MqttPublished(emptyList(), memory)

        override fun parse(
            settings: MqttSettings,
            machineId: String,
            inputs: MqttInputs,
            pinned: MqttMenus,
            topic: String,
            payload: ByteArray,
            retained: Boolean,
        ): MqttInbound {
            parsed += payload to retained
            return answer
        }

        override fun refused(settings: MqttSettings, machineId: String, topic: String, reason: String): List<Publication> {
            refusals += reason
            return listOf(p("event", reason))
        }
    }

    private class Host : MqttLinkHost {
        val ran = mutableListOf<MqttCommand>()
        var authorizedAtRun: (() -> Boolean)? = null
        var answer: String? = null

        /** Set: a command waits for it. */
        var gate: CompletableDeferred<Unit>? = null
        val lines = mutableListOf<String>()

        override fun inputs(nowMs: Long) = MqttInputs(
            nowMs = nowMs, connected = true, readiness = MqttReadiness.Ready, firmwareUpdate = false, scaleConnected = false,
        )

        override fun machine() = MqttMachine(cremaVersion = "test")

        override fun menus() = MqttMenus(profiles = emptyList(), recipes = emptyList())

        override suspend fun run(command: MqttCommand, authorized: () -> Boolean): String? {
            ran += command
            gate?.await()
            authorizedAtRun = authorized
            return answer
        }

        var de1 = true
        var yielded = 0

        override fun hasDe1() = de1

        override fun takenOver() {
            yielded++
        }

        override fun log(line: String) {
            lines += line
        }
    }

    private class Rig(scope: TestScope, fail: MqttFailure? = null) {
        val core = FakeCore()
        val host = Host()
        val clients = mutableListOf<FakeClient>()
        val options = mutableListOf<MqttClientOptions>()
        val dispatcher = StandardTestDispatcher(scope.testScheduler)
        val link = MqttLink(scope.backgroundScope, dispatcher, { o, e -> options += o; FakeClient(e, fail).also { clients += it } }, host, core, { scope.testScheduler.currentTime }, { scope.testScheduler.currentTime })
    }

    private fun config(s: MqttSettings = settings) =
        MqttLinkConfig("broker.local", 1883, null, "crema", "pw-placeholder", s, "de1-test")

    @Test fun `on connect it says online, publishes discovery and subscribes`() = runTest {
        val r = Rig(this)
        r.link.start(config())
        runCurrent()
        val c = r.clients.single()
        assertEquals(listOf("online", "config-1", "config-2"), c.published.map { it.topic })
        assertEquals(listOf("crema/de1-test/power/set"), c.subscribed)
        assertEquals(MqttLinkStatus.Connected(2), r.link.status.value)
        assertEquals("will", r.options.single().will.topic)
    }

    @Test fun `a message is cut to one byte past the cap before the bridge, and its retained flag passed on`() = runTest {
        val r = Rig(this)
        r.core.answer = MqttInbound.NotOurs
        r.link.start(config())
        runCurrent()
        val events = r.clients.single().events
        events.onMessage("crema/de1-test/power/set", ByteArray(10_000) { 'A'.code.toByte() }, retained = false)
        events.onMessage("crema/de1-test/power/set", "ON".toByteArray(), retained = true)
        runCurrent()
        assertEquals(listOf(mqttLink.maxPayload.toInt() + 1, 2), r.core.parsed.map { it.first.size })
        assertEquals(listOf(false, true), r.core.parsed.map { it.second })
    }

    @Test fun `a command's authority ends when the broker link drops, and stays ended after a reconnect`() = runTest {
        val r = Rig(this)
        r.link.start(config())
        runCurrent()
        r.clients.single().events.onMessage("crema/de1-test/power/set", "ON".toByteArray(), retained = false)
        runCurrent()
        val authorized = r.host.authorizedAtRun!!
        assertTrue(authorized())
        r.clients.single().events.onLost(null)
        // Ends at once, before the link's own thread hears of it.
        assertFalse(authorized())
        advanceTimeBy(2 * 1000L + 1)
        runCurrent()
        assertIs<MqttLinkStatus.Connected>(r.link.status.value)
        assertFalse(authorized())
    }

    @Test fun `a command taken with commands on loses its authority when they go off`() = runTest {
        val r = Rig(this)
        r.link.start(config())
        runCurrent()
        r.clients.single().events.onMessage("crema/de1-test/power/set", "ON".toByteArray(), retained = false)
        runCurrent()
        val authorized = r.host.authorizedAtRun!!
        r.link.start(config(settings.copy(commands = false)))
        runCurrent()
        assertFalse(authorized())
    }

    @Test fun `a refused command publishes the core's refusal event, without the payload`() = runTest {
        val r = Rig(this)
        r.host.answer = "Not while the DE1 is busy"
        r.link.start(config())
        runCurrent()
        r.clients.single().events.onMessage("crema/de1-test/power/set", "ON".toByteArray(), retained = false)
        runCurrent()
        assertEquals(listOf("Not while the DE1 is busy"), r.core.refusals)
        assertEquals("event", r.clients.single().published.last().topic)
        assertTrue(r.link.lastCommand.value!!.refused)
    }

    @Test fun `the core's own refusal is published as it says`() = runTest {
        val r = Rig(this)
        r.core.answer = MqttInbound.Refused(MqttInboundRefusedInner("too long", listOf(Publication("event", "{}", false, 0u))))
        r.link.start(config())
        runCurrent()
        r.clients.single().events.onMessage("crema/de1-test/power/set", "ON".toByteArray(), retained = false)
        runCurrent()
        assertTrue(r.host.ran.isEmpty())
        assertEquals("event", r.clients.single().published.last().topic)
    }

    @Test fun `a wrong password retries with a growing wait, capped`() = runTest {
        val r = Rig(this, fail = MqttFailure.WrongPassword)
        r.link.start(config())
        runCurrent()
        val first = r.link.status.value
        assertIs<MqttLinkStatus.Retrying>(first)
        assertEquals(MqttRetryReason.WrongPassword, first.reason)
        assertEquals(2, first.inS)
        advanceTimeBy(2_001)
        runCurrent()
        assertEquals(4, (r.link.status.value as MqttLinkStatus.Retrying).inS)
        assertEquals(60, MqttCore.afterDropS(null, hasDe1 = false, 20))
    }

    @Test fun `a flood is cut to what may wait, and a command that waited too long is refused`() = runTest {
        val r = Rig(this)
        r.link.start(config())
        runCurrent()
        val events = r.clients.single().events
        fun on() = events.onMessage("crema/de1-test/power/set", "ON".toByteArray(), retained = false)
        r.core.answer = MqttInbound.NotOurs
        repeat(1_000) { on() }
        runCurrent()
        // The reader takes the first; the rest of what fits waits behind it.
        assertEquals(MqttLink.INBOX + 1, r.core.parsed.size)
        assertEquals(1, r.host.lines.count { "dropped" in it })
        // One at the DE1, one behind it for longer than a command may wait.
        r.core.answer = MqttInbound.Run(MqttInboundRunInner(MqttCommand.WakeIfAsleep))
        r.host.gate = CompletableDeferred()
        on()
        runCurrent()
        on()
        advanceTimeBy(MqttLink.MAX_WAIT_MS + 1)
        r.host.gate?.complete(Unit)
        runCurrent()
        assertEquals(1, r.host.ran.size)
        assertEquals(listOf(MqttLink.TOO_LATE), r.core.refusals)
        on()
        runCurrent()
        assertEquals(2, r.host.ran.size)
    }

    @Test fun `only a session that lasted a minute starts the waits over`() = runTest {
        val r = Rig(this)
        r.link.start(config())
        runCurrent()
        fun dropAfter(ms: Long): Int {
            advanceTimeBy(ms)
            r.clients.last().events.onLost(null)
            runCurrent()
            val inS = assertIs<MqttLinkStatus.Retrying>(r.link.status.value).inS
            advanceTimeBy(inS * 1000L)
            runCurrent()
            return inS
        }
        assertEquals(listOf(2, 4, 8), listOf(dropAfter(5_000), dropAfter(5_000), dropAfter(59_999)))
        assertEquals(2, dropAfter(60_000))
    }

    @Test fun `it stays off a session another Crema took over, unless this device has the DE1 (#1351)`() = runTest {
        val r = Rig(this)
        r.link.start(config())
        runCurrent()
        assertEquals("crema-de1-test", r.options.single().clientId)
        fun lost(reason: Int?) {
            r.clients.last().events.onLost(reason)
            runCurrent()
        }
        fun retried() {
            val inS = assertIs<MqttLinkStatus.Retrying>(r.link.status.value).inS
            advanceTimeBy(inS * 1000L)
            runCurrent()
            assertIs<MqttLinkStatus.Connected>(r.link.status.value)
        }
        lost(0x8E)
        retried()
        r.host.de1 = false
        // Any other end is retried, with the DE1 or without.
        lost(0x8B)
        retried()
        lost(null)
        retried()
        assertEquals(0, r.host.yielded)
        val last = r.clients.last()
        last.published.clear()
        lost(0x8E)
        assertEquals(1, r.host.yielded)
        assertEquals(MqttLinkStatus.Off, r.link.status.value)
        assertNull(r.link.session)
        // A command that was still on its way runs nowhere here.
        last.events.onMessage("crema/de1-test/power/set", "ON".toByteArray(), retained = false)
        advanceTimeBy(600_000)
        runCurrent()
        assertEquals(4, r.clients.size)
        assertEquals(emptyList(), last.published)
        assertEquals(emptyList(), r.host.ran)
    }

    @Test fun `a command that waited its turn doesn't run once the session was taken over (#1351)`() = runTest {
        val r = Rig(this)
        r.link.start(config())
        runCurrent()
        val events = r.clients.single().events
        events.onMessage("crema/de1-test/power/set", "ON".toByteArray(), retained = false)
        events.onLost(0x8E)
        runCurrent()
        assertTrue(r.host.ran.isEmpty() || !r.host.authorizedAtRun!!())
    }

    @Test fun `an untrusted certificate stops trying until the user trusts it`() = runTest {
        val r = Rig(this, fail = MqttFailure.CertificateUntrusted)
        r.link.start(config())
        advanceUntilIdle()
        assertIs<MqttLinkStatus.Untrusted>(r.link.status.value)
        assertEquals(1, r.clients.size)
    }

    @Test fun `turning MQTT off removes the entities and says offline`() = runTest {
        val r = Rig(this)
        r.link.start(config())
        runCurrent()
        r.link.stop(remove = true)
        runCurrent()
        val c = r.clients.single()
        assertEquals(listOf("config-1", "will"), c.published.drop(3).map { it.topic })
        assertTrue(c.disconnected)
        assertEquals(MqttLinkStatus.Off, r.link.status.value)
        assertNull(r.link.session)
    }

    @Test fun `the config never prints the password`() {
        assertFalse("pw-placeholder" in config().toString())
        assertFalse("pw-placeholder" in MqttSecret(password = "pw-placeholder").toString())
    }
}
