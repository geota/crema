package coffee.crema.mqtt

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import java.net.InetAddress
import java.net.ServerSocket
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The setup sheet's draft and the search behind it (#827). */
@OptIn(ExperimentalCoroutinesApi::class)
class MqttSetupTest {
    private class Rig(scope: TestScope, settings: MqttShellSettings = MqttShellSettings(), secret: MqttSecret = MqttSecret()) {
        var stored = settings
        var secrets = secret
        /** Set: storing a password waits for it. */
        var storing: CompletableDeferred<Unit>? = null
        val found = MutableStateFlow<List<MqttFoundBroker>>(emptyList())
        private var made = 0
        val controller = MqttController(
            scope = scope.backgroundScope,
            dispatcher = StandardTestDispatcher(scope.testScheduler),
            port = object : MqttSessionPort {
                override fun holdsDe1() = true
                override fun machineId(): String? = null
                override fun inputs(nowMs: Long, bound: Boolean, lastShot: coffee.crema.core.MqttLastShot?) = error("not connected")
                override fun lastShot(): MqttRecordedShot? = null
                override fun machine() = error("not connected")
                override fun menus() = error("not connected")
                override suspend fun armRecipe(id: String, authorized: () -> Boolean) = error("not connected")
                override suspend fun pickProfile(id: String, authorized: () -> Boolean) = error("no command")
                override fun log(line: String) {}
            },
            power = MqttPower(
                object : MqttPowerCore {
                    override fun wake(nowMs: Long) = error("no command")
                    override fun askSleep(nowMs: Long) = error("no command")
                    override fun admitSleep(intent: UInt, token: String, nowMs: Long) = error("no command")
                    override fun acceptSleep(token: String, nowMs: Long) = false
                    override fun cancel(intent: UInt) {}
                },
                deliver = { _, _, _ -> }, apply = {}, latestState = { null }, now = { 0L }, sleepAccepted = {},
            ),
            settingsStore = object : MqttShellSettingsStore {
                override suspend fun load() = stored
                override suspend fun save(settings: MqttShellSettings) = true.also { stored = settings }
                override suspend fun erase() = true
            },
            secretStore = object : MqttSecretStore {
                override suspend fun load() = secrets
                override suspend fun save(secret: MqttSecret): Boolean {
                    storing?.await()
                    secrets = secret
                    return true
                }
                override suspend fun erase() = true
            },
            connector = { _, _ -> error("no DE1, no link") },
            now = { 0L },
            elapsed = { 0L },
        )
        val setup = MqttSetup(scope.backgroundScope, controller, search = { found }, makePassword = { "pw-made-${++made}" })
        val state get() = assertNotNull(setup.state.value)

        init {
            controller.start()
            scope.runCurrent()
        }
    }

    private val ha = MqttFoundBroker("Home Assistant", "homeassistant.local", listOf(1883, 8883), announced = false)

    @Test fun `find, sign in, connect, and nothing is in force before Connect`() = runTest {
        val r = Rig(this)
        r.setup.open()
        runCurrent()
        assertFalse(r.state.canNext)
        r.found.value = listOf(ha)
        runCurrent()
        r.setup.pick(ha)
        // It answers encrypted, so that's the way in.
        assertEquals(Triple("homeassistant.local", "8883", true), Triple(r.state.host, r.state.port, r.state.tls))
        r.setup.next()
        runCurrent()
        assertEquals(MqttSignIn.Generated, r.state.signIn)
        assertEquals("pw-made-1", r.state.made)
        // Kept, so it is still the one pasted into the broker after a restart, but for no broker yet.
        assertEquals("pw-made-1", r.secrets.pending)
        assertNull(r.secrets.password)
        assertEquals(MqttShellSettings(), r.controller.settings.value)
        r.setup.connect()
        runCurrent()
        assertEquals(MqttSetupStep.Connect, r.state.step)
        val s = r.controller.settings.value
        assertTrue(s.enabled && s.foundHere)
        assertFalse(s.publish.commands)
        assertEquals("pw-made-1", r.secrets.passwordFor(MqttBroker("homeassistant.local", 8883, tls = true)))
        assertNull(r.secrets.pending)
    }

    @Test fun `closing the sheet changes nothing, and the same password shows again`() = runTest {
        val r = Rig(this)
        r.setup.open()
        r.setup.enterAddress()
        // Typed letter by letter, it is split only at Next.
        val typed = "broker.local:1884"
        for (n in 1..typed.length) r.setup.setHost(typed.take(n))
        assertEquals(typed, r.state.host)
        assertFalse(r.state.copy(host = "broker.local:").canNext)
        assertFalse(r.state.copy(host = "broker.local:99999").canNext)
        r.setup.next()
        runCurrent()
        assertEquals("broker.local" to "1884", r.state.host to r.state.port)
        r.setup.close()
        assertEquals(MqttShellSettings(), r.controller.settings.value)
        r.setup.open(MqttSetupStep.SignIn)
        runCurrent()
        assertEquals("pw-made-1", r.state.made)
        r.setup.newPassword()
        runCurrent()
        assertEquals("pw-made-2", r.state.made)
    }

    @Test fun `an own sign-in needs both, and an empty field keeps the password already there`() = runTest {
        val broker = MqttBroker("broker.local", 1883, tls = false)
        val r = Rig(this, MqttShellSettings(host = "broker.local", signIn = MqttSignIn.Own, username = "placeholder"), MqttSecret("pw-own", broker))
        r.setup.open(MqttSetupStep.SignIn)
        runCurrent()
        assertTrue(r.state.hasKept)
        // Another username needs its own confirmation, not another password.
        r.setup.setUsername("")
        r.setup.connect()
        runCurrent()
        assertEquals("Enter the username.", r.state.problem)
        r.setup.setUsername("placeholder-2")
        r.setup.connect()
        runCurrent()
        assertEquals("pw-own", r.secrets.passwordFor(broker))
        assertEquals("placeholder-2", r.controller.settings.value.signInUsername)
        // No sign-in forgets it.
        r.setup.back()
        r.setup.setSignIn(MqttSignIn.None)
        r.setup.connect()
        runCurrent()
        assertNull(r.secrets.password)
        r.setup.back()
        r.setup.setSignIn(MqttSignIn.Own)
        r.setup.connect()
        runCurrent()
        assertEquals("Enter the password.", r.state.problem)
    }

    @Test fun `the generated password never becomes the own one`() = runTest {
        val broker = MqttBroker("broker.local", 1883, tls = false)
        val r = Rig(this, MqttShellSettings(host = "broker.local"), MqttSecret("pw-made-0", broker))
        r.setup.open(MqttSetupStep.SignIn)
        runCurrent()
        assertEquals("pw-made-0", r.state.made)
        r.setup.setSignIn(MqttSignIn.Own)
        r.setup.setUsername("placeholder")
        r.setup.connect()
        runCurrent()
        assertEquals("Enter the password.", r.state.problem)
    }

    @Test fun `another address gets a new password, and the old one is back with its broker`() = runTest {
        val broker = MqttBroker("broker.local", 1883, tls = false)
        val r = Rig(this, MqttShellSettings(host = "broker.local"), MqttSecret("pw-made-0", broker))
        fun shownFor(host: String): String? {
            r.setup.setHost(host)
            assertNull(r.state.made)
            r.setup.next()
            runCurrent()
            return r.state.made.also { r.setup.back() }
        }
        r.setup.open()
        assertEquals("pw-made-1", shownFor("other.local"))
        assertEquals("pw-made-0", shownFor("broker.local"))
        assertEquals("pw-made-1", shownFor("third.local"))
    }

    @Test fun `an own password is typed again for another address`() = runTest {
        val broker = MqttBroker("broker.local", 1883, tls = false)
        val r = Rig(this, MqttShellSettings(host = "broker.local", signIn = MqttSignIn.Own, username = "placeholder"), MqttSecret("pw-own", broker))
        r.setup.open(MqttSetupStep.SignIn)
        runCurrent()
        r.setup.setTyped("pw-typed-here")
        r.setup.back()
        r.setup.setHost("other.local")
        r.setup.next()
        runCurrent()
        assertFalse(r.state.hasKept)
        assertNull(r.state.typed)
        r.setup.connect()
        runCurrent()
        assertEquals("Enter the password.", r.state.problem)
        assertEquals(broker, r.secrets.broker)
        assertEquals("broker.local", r.controller.settings.value.host)
        // From plain to TLS on the same host it may stay.
        r.setup.open(tls = true)
        r.setup.next()
        runCurrent()
        assertTrue(r.state.hasKept)
    }

    @Test fun `the last step says commands went off for the new broker`() = runTest {
        val s = MqttShellSettings(host = "broker.local")
        val r = Rig(this, s.copy(publish = s.publish.copy(commands = true)))
        r.setup.open()
        r.setup.setHost("other.local")
        r.setup.setSignIn(MqttSignIn.None)
        r.setup.connect()
        runCurrent()
        assertTrue(r.state.commandsWentOff)
        assertFalse(r.controller.settings.value.publish.commands)
    }

    /** A setup whose Connect is waiting for the password to be stored, commands allowed for the broker before. */
    private fun TestScope.connecting(): Rig {
        val s = MqttShellSettings(host = "broker.local")
        val r = Rig(this, s.copy(publish = s.publish.copy(commands = true)))
        r.setup.open()
        r.setup.setHost("other.local")
        r.setup.next()
        runCurrent()
        r.storing = CompletableDeferred()
        r.setup.connect()
        runCurrent()
        assertTrue(r.state.busy)
        return r
    }

    /** That Connect still went through, as the page shows it. */
    private fun TestScope.assertWentThrough(r: Rig) {
        r.storing?.complete(Unit)
        runCurrent()
        val s = r.controller.settings.value
        assertEquals("other.local" to true, s.host to s.enabled)
        assertFalse(s.publish.commands)
        assertEquals("pw-made-1", r.secrets.passwordFor(s.broker))
    }

    @Test fun `Back while it connects stays back, with the search running once`() = runTest {
        val r = connecting()
        r.setup.back()
        runCurrent()
        assertFalse(r.state.busy)
        assertWentThrough(r)
        assertEquals(MqttSetupStep.Find, r.state.step)
        assertEquals(1, r.found.subscriptionCount.value)
        // On again from here, to the end, and the search stops.
        r.setup.next()
        runCurrent()
        r.setup.connect()
        runCurrent()
        assertEquals(MqttSetupStep.Connect, r.state.step)
        assertEquals(0, r.found.subscriptionCount.value)
    }

    @Test fun `Close while it connects stays closed, and a sheet opened since isn't moved`() = runTest {
        val closed = connecting()
        closed.setup.close()
        assertWentThrough(closed)
        assertNull(closed.setup.state.value)
        val reopened = connecting()
        reopened.setup.close()
        reopened.setup.open()
        assertWentThrough(reopened)
        assertEquals(MqttSetupStep.Find, reopened.state.step)
        assertEquals(1, reopened.found.subscriptionCount.value)
    }

    @Test fun `another encryption takes its usual port along, and an unusual one stays`() = runTest {
        val r = Rig(this, MqttShellSettings(host = "broker.local", port = 1883))
        r.setup.open(tls = true)
        assertEquals("8883" to true, r.state.port to r.state.tls)
        r.setup.setTls(false)
        assertEquals("1883", r.state.port)
        r.setup.setPort("9001")
        r.setup.setTls(true)
        assertEquals("9001", r.state.port)
        // Still a draft.
        assertFalse(r.controller.settings.value.tls)
    }

    @Test fun `after 5 s with nothing found, the address is the way on`() = runTest {
        val r = Rig(this)
        r.setup.open()
        advanceTimeBy(4_999)
        assertFalse(r.state.nothingFound)
        advanceTimeBy(2)
        assertTrue(r.state.nothingFound)
        r.found.value = listOf(ha)
        runCurrent()
        assertFalse(r.state.nothingFound)
    }

    @Test fun `the search runs only on the first step`() = runTest {
        val r = Rig(this)
        r.setup.open()
        runCurrent()
        assertEquals(1, r.found.subscriptionCount.value)
        r.setup.enterAddress()
        r.setup.setHost("broker.local")
        r.setup.next()
        runCurrent()
        assertEquals(0, r.found.subscriptionCount.value)
        r.setup.back()
        runCurrent()
        assertEquals(1, r.found.subscriptionCount.value)
        r.setup.close()
        runCurrent()
        assertEquals(0, r.found.subscriptionCount.value)
    }

    @Test fun `what isn't a host is refused with the reason`() {
        for (ok in listOf("homeassistant.local", "192.168.1.10", "fe80::1%wlan0", "my_broker")) assertNull(mqttHostProblem(ok), ok)
        for (bad in listOf("", "mqtt://broker.local", "user:pw@broker.local", "broker.local/x", "two words")) assertNotNull(mqttHostProblem(bad), bad)
    }

    @Test fun `no password in the state's words`() {
        assertFalse("pw-" in MqttSetupState(made = "pw-made", typed = "pw-typed").toString())
        assertFalse("pw-" in MqttSecret(password = "pw-a", pending = "pw-b").toString())
    }

    // ── The search ───────────────────────────────────────────────────────

    private val ip = InetAddress.getByAddress(byteArrayOf(192.toByte(), 168.toByte(), 1, 10))

    @Test fun `it lists what announces a broker, and the Home Assistants with a port that answers`() = runTest {
        val events = mapOf(MqttFinder.MQTT to MutableSharedFlow<MqttServiceEvent>(8, 8), MqttFinder.HOME_ASSISTANT to MutableSharedFlow(8, 8))
        val tried = mutableListOf<Int>()
        var open = setOf(8883)
        val finder = MqttFinder(
            browse = { events.getValue(it) },
            answers = { _, port -> tried += port; port in open },
            lookup = { if (it == "homeassistant.local") listOf(ip) else emptyList() },
        )
        var list = emptyList<MqttFoundBroker>()
        backgroundScope.launch { finder.search().collect { list = it } }
        runCurrent()
        events.getValue(MqttFinder.MQTT).emit(MqttServiceEvent.Found("a", MqttService("pi-broker", ip, 1884)))
        events.getValue(MqttFinder.HOME_ASSISTANT).emit(
            MqttServiceEvent.Found("b", MqttService("Home", ip, 8123, mapOf("internal_url" to "http://homeassistant.local:8123"))),
        )
        runCurrent()
        assertEquals(
            listOf(MqttFoundBroker("Home", "homeassistant.local", listOf(8883), false), MqttFoundBroker("pi-broker", "192.168.1.10", listOf(1884), true)),
            list,
        )
        assertEquals(setOf(1883, 8883), tried.toSet())
        // A name that leads somewhere else isn't used; one with no broker isn't listed; one that left goes.
        events.getValue(MqttFinder.HOME_ASSISTANT).emit(
            MqttServiceEvent.Found("b", MqttService("Home", ip, 8123, mapOf("internal_url" to "http://elsewhere.example:8123"))),
        )
        events.getValue(MqttFinder.MQTT).emit(MqttServiceEvent.Lost("a"))
        runCurrent()
        assertEquals(listOf("192.168.1.10"), list.map { it.host })
        open = emptySet()
        events.getValue(MqttFinder.HOME_ASSISTANT).emit(MqttServiceEvent.Found("c", MqttService("Other", ip, 8123)))
        runCurrent()
        assertEquals(1, list.size)
    }

    @Test fun `a port is tried without sending a byte, and one that hangs up doesn't count`() = runTest {
        val loopback = InetAddress.getLoopbackAddress()
        ServerSocket(0, 1, loopback).use { server ->
            var received = -2
            val accept = Thread { server.accept().use { received = it.getInputStream().read() } }.also { it.start() }
            assertTrue(portAnswers(loopback, server.localPort))
            accept.join(5_000)
            // End of stream: nothing came before it closed.
            assertEquals(-1, received)
        }
        ServerSocket(0, 1, loopback).use { server ->
            Thread { server.accept().close() }.start()
            assertFalse(portAnswers(loopback, server.localPort))
        }
        val closed = ServerSocket(0, 1, loopback).use { it.localPort }
        assertFalse(portAnswers(loopback, closed))
    }
}
