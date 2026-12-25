package coffee.crema.mqtt

import coffee.crema.core.HeadlessOutcome
import coffee.crema.core.HeadlessResult
import coffee.crema.core.MqttCommand
import coffee.crema.core.MqttCompletedShot
import coffee.crema.core.MqttInbound
import coffee.crema.core.MqttInboundRunInner
import coffee.crema.core.MqttInputs
import coffee.crema.core.MqttLastShot
import coffee.crema.core.MqttMachine
import coffee.crema.core.MqttMemory
import coffee.crema.core.MqttMenus
import coffee.crema.core.MqttPinned
import coffee.crema.core.MqttPublished
import coffee.crema.core.MqttReadiness
import coffee.crema.core.MqttSettings
import coffee.crema.core.Publication
import coffee.crema.core.ShotDisposition
import coffee.crema.core.ShotEffectsInput
import kotlinx.coroutines.CompletableDeferred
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

    private fun typed(text: String) = MqttPasswordChoice.Typed(text)

    private val broker = MqttBroker("broker.local", 1883, tls = false)

    private class Settings(var value: MqttShellSettings) : MqttShellSettingsStore {
        var saves = true

        /** Set: a save waits for it. */
        var gate: CompletableDeferred<Unit>? = null
        override suspend fun load() = value

        override suspend fun save(settings: MqttShellSettings): Boolean {
            gate?.await()
            if (saves) value = settings
            return saves
        }

        override suspend fun erase(): Boolean {
            value = MqttShellSettings()
            return true
        }
    }

    private class Secrets(var value: MqttSecret) : MqttSecretStore {
        override suspend fun load() = value

        var saves = true

        override suspend fun save(secret: MqttSecret): Boolean {
            if (saves) value = secret
            return saves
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
        var last: MqttRecordedShot? = null

        override fun holdsDe1() = holds

        override fun machineId() = id

        override fun lastShot() = last

        override fun inputs(nowMs: Long, bound: Boolean, lastShot: MqttLastShot?) = MqttInputs(
            nowMs = nowMs, connected = bound, readiness = if (bound) MqttReadiness.Ready else MqttReadiness.NotConnected,
            firmwareUpdate = false, scaleConnected = false, lastShot = lastShot,
        )

        override fun machine() = MqttMachine(cremaVersion = "test")

        var pins = listOf(MqttPinned("p-1", "Placeholder Profile", custom = false))
        val picked = mutableListOf<String>()

        /** Run as a pick reaches its turn. */
        var atPick: suspend () -> Unit = {}

        override fun menus() = MqttMenus(profiles = pins, recipes = emptyList())

        override suspend fun pickProfile(id: String, authorized: () -> Boolean): String? {
            atPick()
            if (!authorized()) return mqttLink.commandsOff
            picked += id
            return null
        }

        val armed = mutableListOf<String>()

        override suspend fun armRecipe(id: String, authorized: () -> Boolean): String? {
            atPick()
            if (!authorized()) return mqttLink.commandsOff
            armed += id
            return null
        }

        override fun log(line: String) {
            lines += line
        }
    }

    private class Core : MqttCoreBridges() {
        var answer: MqttInbound = MqttInbound.Run(MqttInboundRunInner(MqttCommand.WakeIfAsleep))
        var failWith: String? = null
        private fun p(topic: String, payload: String = "x") = Publication(topic, payload, retain = true, qos = 1u)
        override fun will(settings: MqttSettings, machineId: String) = p("$machineId/will", "offline")
        override fun online(settings: MqttSettings, machineId: String) = failWith?.let { error(it) } ?: p("$machineId/online", "online")
        override fun subscriptions(settings: MqttSettings, machineId: String) = listOf("$machineId/power/set")
        override fun discovery(settings: MqttSettings, machineId: String, machine: MqttMachine, pinned: MqttMenus) = listOf(p("$machineId/config", pinned.profiles.joinToString { it.name }))
        override fun discoveryRemoval(settings: MqttSettings, machineId: String) = listOf(p("$machineId/config", ""))
        override fun publications(settings: MqttSettings, machineId: String, memory: MqttMemory, inputs: MqttInputs) =
            MqttPublished(listOf(p("$machineId/state", "{\"connected\":${inputs.connected},\"last\":\"${inputs.lastShot?.endedAt}\"}")) + listOfNotNull(inputs.completedShot?.let { p("$machineId/shot", it.id) }), memory)
        override fun parse(settings: MqttSettings, machineId: String, inputs: MqttInputs, pinned: MqttMenus, topic: String, payload: ByteArray, retained: Boolean) = failWith?.let { error(it) } ?: answer
        override fun refused(settings: MqttSettings, machineId: String, topic: String, reason: String) = listOf(p("$machineId/event", reason))
        override fun check(settings: MqttSettings): String? = null
    }

    private class Client(val events: MqttClientEvents, val options: MqttClientOptions, val gate: CompletableDeferred<Unit>? = null, val shows: String? = null) : MqttClientPort {
        val published = mutableListOf<Publication>()
        override suspend fun connect() {
            gate?.await()
            val pin = options.tls?.trustedFingerprint
            if (options.tls != null && shows != null && shows != pin) {
                throw MqttConnectException(if (pin == null) MqttFailure.CertificateUntrusted else MqttFailure.CertificateChanged, shows)
            }
        }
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

    private inner class Rig(scope: TestScope, settings: MqttShellSettings, broker: MqttBroker = this.broker) {
        /** The certificate fingerprint a TLS broker shows. */
        var shows: String? = null
        val port = Port()
        val core = Core()
        val power = PowerCore()
        val clients = mutableListOf<Client>()
        val written = mutableListOf<String>()
        val settingsStore = Settings(settings)
        val secrets = Secrets(MqttSecret(password = password, broker = broker))
        /** Set: a connect waits for it. */
        var gate: CompletableDeferred<Unit>? = null
        var guardedBy: () -> Unit = {}
        val controller = MqttController(
            scope = scope.backgroundScope,
            dispatcher = StandardTestDispatcher(scope.testScheduler),
            port = port,
            power = MqttPower(
                power,
                deliver = { out, guard, settle -> guardedBy(); val ok = guard(); if (ok) written += out; settle(ok) },
                apply = {},
                latestState = { 0x00 },
                now = { 0L },
                sleepAccepted = {},
            ),
            settingsStore = settingsStore,
            secretStore = secrets,
            connector = { o, e -> Client(e, o, gate, shows).also { clients += it } },
            core = core,
            now = { scope.testScheduler.currentTime },
            elapsed = { scope.testScheduler.currentTime },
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

    @Test fun `a profile pick runs while everything holds, and not once commands went off before its turn`() = runTest {
        val r = Rig(this, on)
        r.core.answer = MqttInbound.Run(MqttInboundRunInner(MqttCommand.SelectProfile(coffee.crema.core.MqttCommandSelectProfileInner("p-1"))))
        r.controller.start()
        runCurrent()
        r.clients.single().events.onMessage("de1-a/profile/set", "Placeholder Profile".toByteArray(), retained = false)
        runCurrent()
        assertEquals(listOf("p-1"), r.port.picked)
        assertFalse(r.controller.link.lastCommand.value!!.refused)

        r.port.atPick = { r.controller.update { it.copy(publish = it.publish.copy(commands = false)) }; r.port.id = "de1-b" }
        r.clients.single().events.onMessage("de1-a/profile/set", "Placeholder Profile".toByteArray(), retained = false)
        runCurrent()
        assertEquals(listOf("p-1"), r.port.picked, "nothing more")
        assertTrue(r.controller.link.lastCommand.value!!.refused)
        assertTrue(r.written.isEmpty(), "a pick writes no power command")
    }

    @Test fun `a recipe pick runs while everything holds, and not once commands went off before its turn`() = runTest {
        val r = Rig(this, on)
        r.core.answer = MqttInbound.Run(MqttInboundRunInner(MqttCommand.ArmRecipe(coffee.crema.core.MqttCommandArmRecipeInner("recipe:white"))))
        r.controller.start()
        runCurrent()
        r.clients.single().events.onMessage("de1-a/recipe/set", "Placeholder White".toByteArray(), retained = false)
        runCurrent()
        assertEquals(listOf("recipe:white"), r.port.armed)

        r.port.atPick = {
            r.controller.update { it.copy(publish = it.publish.copy(commands = false)) }
            kotlinx.coroutines.yield()
        }
        r.clients.single().events.onMessage("de1-a/recipe/set", "Placeholder White".toByteArray(), retained = false)
        runCurrent()
        assertEquals(listOf("recipe:white"), r.port.armed, "nothing more")
        assertTrue(r.controller.link.lastCommand.value!!.refused)
        assertTrue(r.written.isEmpty(), "an arm writes no power command")
    }

    @Test fun `a changed pin is announced again`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        fun options() = r.clients.single().published.filter { it.topic == "de1-a/config" }.map { it.payload }
        assertEquals(listOf("Placeholder Profile"), options())
        r.port.pins += MqttPinned("p-2", "Other Profile", custom = false)
        testScheduler.advanceTimeBy(2_500)
        runCurrent()
        assertEquals(listOf("Placeholder Profile", "Placeholder Profile, Other Profile"), options())
    }

    @Test fun `a restore stops the link, connects to nothing, and turns nothing on (#1296)`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        assertEquals(1, r.clients.size)
        // The same broker and sign-in, so the kept password would do.
        assertTrue(r.controller.restore(on.copy(tls = false)))
        runCurrent()
        assertEquals(MqttLinkStatus.Off, r.controller.link.status.value)
        assertEquals(1, r.clients.size)
        assertFalse(r.settingsStore.value.enabled)
        assertTrue(r.settingsStore.value.publish.commands)
        assertEquals(password, r.secrets.value.password)

        // Another broker: commands go off, and the same one again doesn't bring them back.
        r.controller.restore(on.copy(host = "other.local"))
        assertFalse(r.settingsStore.value.publish.commands)
        r.controller.restore(on.copy(host = "other.local"))
        assertFalse(r.settingsStore.value.publish.commands)
        r.controller.restore(on)
        runCurrent()
        assertFalse(r.settingsStore.value.publish.commands)
        assertEquals(1, r.clients.size)
    }

    @Test fun `a restore forgets a password kept for another kind of sign-in, and says what it couldn't store`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        assertTrue(r.controller.restore(on.copy(signIn = MqttSignIn.Own, username = "placeholder-user")))
        assertNull(r.secrets.value.password)
        r.settingsStore.saves = false
        assertFalse(r.controller.restore(on.copy(signIn = MqttSignIn.Own)))
        assertFalse(r.controller.settings.value.enabled)
    }

    @Test fun `off holds at once and after a failed save, until turned on again`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        r.settingsStore.saves = false
        r.controller.update { it.copy(publish = it.publish.copy(commands = false)) }
        runCurrent()
        // The store still says on; what is in force doesn't.
        assertTrue(r.settingsStore.value.publish.commands)
        assertFalse(r.controller.settings.value.publish.commands)
        r.controller.update { it.copy(publish = it.publish.copy(live = true)) }
        r.controller.update { it.copy(enabled = false) }
        runCurrent()
        assertEquals(MqttLinkStatus.Off, r.controller.link.status.value)
        assertFalse(r.controller.settings.value.enabled)
        r.controller.update { it.copy(enabled = true) }
        runCurrent()
        assertTrue(r.controller.settings.value.enabled)
        assertFalse(r.controller.settings.value.publish.commands)
        r.clients.last().events.onMessage("de1-a/power/set", "ON".toByteArray(), retained = false)
        runCurrent()
        assertTrue(r.written.isEmpty())
    }

    @Test fun `off is in force while a connect is still under way`() = runTest {
        val r = Rig(this, on)
        r.gate = CompletableDeferred()
        r.controller.start()
        runCurrent()
        r.controller.update { it.copy(publish = it.publish.copy(commands = false)) }
        runCurrent()
        assertFalse(r.controller.settings.value.publish.commands)
        assertFalse(r.settingsStore.value.publish.commands)
        r.gate?.complete(Unit)
    }

    @Test fun `a CONNACK after MQTT went off publishes nothing`() = runTest {
        for (change in listOf<(MqttShellSettings) -> MqttShellSettings>({ it.copy(enabled = false) }, { it.copy(host = "other.local") })) {
            val r = Rig(this, on)
            val connack = CompletableDeferred<Unit>()
            r.gate = connack
            r.controller.start()
            runCurrent()
            // The save is slow too: the change holds before it lands.
            r.settingsStore.gate = CompletableDeferred()
            r.controller.update(change = change)
            runCurrent()
            connack.complete(Unit)
            runCurrent()
            assertTrue(r.clients.single().published.isEmpty())
            assertEquals(MqttLinkStatus.Off, r.controller.link.status.value)
        }
    }

    @Test fun `a password shown in the setup stays out of use until Connect`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        assertEquals("pw-made-1", r.controller.madePassword(fresh = false) { "pw-made-1" })
        assertEquals("pw-made-1", r.controller.madePassword(fresh = false) { "pw-made-2" })
        assertEquals("pw-made-3", r.controller.madePassword(fresh = true) { "pw-made-3" })
        // A restart of the link still signs in with the one in use.
        r.controller.reconnect()
        runCurrent()
        assertEquals(listOf(password, password), r.clients.map { it.options.password })
        assertEquals(password, r.secrets.value.password)
        // Not stored: nothing changes, neither the broker nor the password.
        r.secrets.saves = false
        assertEquals(MqttConnectResult.NotStored, r.controller.connect(MqttPasswordChoice.Made("pw-made-3")) { it.copy(host = "other.local") })
        runCurrent()
        assertEquals("broker.local", r.controller.settings.value.host)
        assertEquals(2, r.clients.size)
        r.secrets.saves = true
        assertTrue(r.controller.connect(MqttPasswordChoice.Made("pw-made-3")) { it.copy(host = "other.local") } is MqttConnectResult.Connecting)
        runCurrent()
        assertEquals("other.local" to "pw-made-3", r.clients.last().options.let { it.host to it.password })
        assertNull(r.secrets.value.pending)
    }

    // ── What stays with its broker ───────────────────────────────────────

    @Test fun `a kept password goes to no other broker, whatever the setup asks`() = runTest {
        val made = Rig(this, on)
        made.controller.start()
        runCurrent()
        val kept = MqttPasswordChoice.Kept
        for (move in listOf<(MqttShellSettings) -> MqttShellSettings>({ it.copy(host = "other.local") }, { it.copy(port = 1884) }, { it.copy(host = "other.local", port = 8883, tls = true) })) {
            assertEquals(MqttConnectResult.NoPassword, made.controller.connect(kept, move))
            // Nor the one shown in the setup.
            assertEquals(MqttConnectResult.NoPassword, made.controller.connect(MqttPasswordChoice.Made(password), move))
        }
        // A password Crema made isn't the user's own.
        assertEquals(MqttConnectResult.NoPassword, made.controller.connect(kept) { it.copy(signIn = MqttSignIn.Own, username = "placeholder") })
        runCurrent()
        assertEquals(1, made.clients.size)
        assertEquals("broker.local", made.controller.settings.value.host)
        // The same host, encrypted from now on, may keep it; then never in the clear again.
        assertTrue(made.controller.connect(kept) { it.copy(port = 8883, tls = true) } is MqttConnectResult.Connecting)
        runCurrent()
        assertEquals(password, made.clients.last().options.password)
        assertEquals(MqttConnectResult.NoPassword, made.controller.connect(kept) { it.copy(port = 1883, tls = false) })
    }

    @Test fun `commands go off with another broker or no sign-in, on every path`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        fun allow() {
            r.controller.update { it.copy(publish = it.publish.copy(commands = true)) }
            runCurrent()
            assertTrue(r.controller.settings.value.publish.commands)
        }
        allow()
        // The same broker again, and encrypted: they stay.
        assertEquals(MqttConnectResult.Connecting(commandsWentOff = false), r.controller.connect(typed("pw-2")) { it.copy(port = 8883, tls = true) })
        runCurrent()
        assertTrue(r.controller.settings.value.publish.commands)
        assertEquals(MqttConnectResult.Connecting(commandsWentOff = true), r.controller.connect(typed("pw-3")) { it.copy(host = "other.local") })
        runCurrent()
        assertFalse(r.controller.settings.value.publish.commands)
        assertFalse(r.clients.last().options.host == "broker.local")
        allow()
        assertEquals(MqttConnectResult.Connecting(commandsWentOff = true), r.controller.connect(MqttPasswordChoice.None) { it.copy(signIn = MqttSignIn.None) })
        runCurrent()
        assertFalse(r.controller.settings.value.publish.commands)
        allow()
        // Not only the setup: any change of the address.
        r.controller.update { it.copy(host = "third.local") }
        runCurrent()
        assertFalse(r.controller.settings.value.publish.commands)
    }

    // ── The certificate question ─────────────────────────────────────────

    private val tls = on.copy(port = 8883, tls = true)

    private fun TestScope.asked(shows: String, trusted: MqttTrust? = null): Pair<Rig, MqttLinkStatus.Untrusted> {
        val r = Rig(this, tls.copy(trusted = trusted), broker = tls.broker)
        r.shows = shows
        r.controller.start()
        runCurrent()
        return r to r.controller.link.status.value as MqttLinkStatus.Untrusted
    }

    @Test fun `trust saves the certificate for its broker and connects, and another one asks again`() = runTest {
        val (r, question) = asked("AA:01")
        assertFalse(question.changed)
        // It waits for the answer, without trying again.
        testScheduler.advanceTimeBy(600_000)
        runCurrent()
        assertEquals(1, r.clients.size)
        r.controller.trust(question)
        runCurrent()
        assertEquals(MqttTrust("broker.local", 8883, "AA:01"), r.settingsStore.value.trusted)
        assertTrue(r.controller.link.status.value is MqttLinkStatus.Connected)
        // The broker shows another: the old and the new are both there to compare.
        r.shows = "BB:02"
        r.controller.reconnect()
        runCurrent()
        val changed = r.controller.link.status.value as MqttLinkStatus.Untrusted
        assertEquals("BB:02" to "AA:01", changed.fingerprint to changed.trusted)
        assertEquals("AA:01", r.settingsStore.value.trusted?.fingerprint)
    }

    @Test fun `a certificate trusted for another broker counts for nothing`() = runTest {
        for (other in listOf(MqttTrust("other.local", 8883, "AA:01"), MqttTrust("broker.local", 8884, "AA:01"))) {
            val (r, question) = asked("AA:01", trusted = other)
            assertFalse(question.changed)
            assertNull(r.clients.last().options.tls?.trustedFingerprint)
        }
    }

    @Test fun `a late Trust saves nothing once MQTT is off, erased or moved`() = runTest {
        val ends = listOf<suspend (Rig) -> Unit>(
            { it.controller.update { s -> s.copy(enabled = false) } },
            { it.controller.eraseStored() },
            { it.controller.update { s -> s.copy(host = "other.local") } },
            { it.controller.update { s -> s.copy(port = 8884) } },
            { it.controller.update { s -> s.copy(tls = false) } },
        )
        for (end in ends) {
            val (r, question) = asked("AA:01")
            end(r)
            runCurrent()
            assertTrue(r.controller.link.status.value !== question)
            r.controller.trust(question)
            runCurrent()
            assertNull(r.controller.settings.value.trusted)
            assertNull(r.settingsStore.value.trusted)
        }
        // The broker shows another certificate by now: the answer was about the old one.
        val (moved, old) = asked("AA:01")
        moved.shows = "BB:02"
        moved.controller.reconnect()
        runCurrent()
        moved.controller.trust(old)
        runCurrent()
        assertNull(moved.settingsStore.value.trusted)
        assertEquals("BB:02", (moved.controller.link.status.value as MqttLinkStatus.Untrusted).fingerprint)
        // Tapped before the change got through: still nothing.
        val (r, question) = asked("AA:01")
        r.controller.update { it.copy(enabled = false) }
        r.controller.trust(question)
        runCurrent()
        assertNull(r.settingsStore.value.trusted)
    }

    @Test fun `any change of the settings ends a command waiting for its write`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        // The save hasn't landed, so the link hasn't been told yet either.
        r.settingsStore.gate = CompletableDeferred()
        r.guardedBy = {
            r.controller.update { it.copy(host = "other.local") }
            runCurrent()
        }
        r.clients.single().events.onMessage("de1-a/power/set", "ON".toByteArray(), retained = false)
        runCurrent()
        assertTrue(r.written.isEmpty())
    }

    @Test fun `a new password connects again, with the new one`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        assertTrue(r.controller.connect(typed("pw-placeholder-2")) { it } is MqttConnectResult.Connecting)
        runCurrent()
        assertEquals(listOf(password, "pw-placeholder-2"), r.clients.map { it.options.password })
        // Nothing changed: no restart.
        r.controller.apply()
        runCurrent()
        assertEquals(2, r.clients.size)
    }

    @Test fun `the password goes only to the broker it was confirmed for`() = runTest {
        for (other in listOf<(MqttShellSettings) -> MqttShellSettings>(
            { it.copy(host = "other.local") },
            { it.copy(port = 1884) },
        )) {
            val r = Rig(this, on)
            r.controller.start()
            runCurrent()
            r.controller.update(change = other)
            runCurrent()
            assertEquals(MqttWaiting.Password, r.controller.waiting.value)
            assertEquals(1, r.clients.size)
            assertEquals(MqttLinkStatus.Off, r.controller.link.status.value)
            // Confirmed for the new one.
            r.controller.connect(typed(password)) { it }
            runCurrent()
            assertEquals(2, r.clients.size)
        }
        // A TLS sign-in never goes out in the clear.
        val r = Rig(this, on)
        r.secrets.value = MqttSecret(password = password, broker = broker.copy(tls = true))
        r.controller.start()
        runCurrent()
        assertEquals(MqttWaiting.Password, r.controller.waiting.value)
        assertTrue(r.clients.isEmpty())
    }

    @Test fun `only a shot that finished since this broker was reached is published`() = runTest {
        val r = Rig(this, on)
        fun shot(at: Long, name: String) = MqttRecordedShot(at, MqttLastShot(endedAt = name))
        fun last(c: Client) = c.published.last { it.topic.endsWith("/state") }.payload
        advanceTimeBy(10_000)
        r.port.last = shot(5_000, "before")
        r.controller.start()
        runCurrent()
        advanceTimeBy(1_500)
        assertTrue("null" in last(r.clients.single()), last(r.clients.single()))
        r.port.last = shot(testScheduler.currentTime, "during")
        advanceTimeBy(1_500)
        assertTrue("during" in last(r.clients.single()))
        // A dropped link to the same broker keeps it.
        r.clients.single().events.onLost(null)
        advanceTimeBy(5_000)
        assertEquals(2, r.clients.size)
        assertTrue("during" in last(r.clients.last()))
        // Another broker never hears of it.
        r.secrets.value = MqttSecret()
        r.controller.update { it.copy(host = "other.local", signIn = MqttSignIn.None) }
        advanceTimeBy(1_500)
        assertEquals("other.local", r.clients.last().options.host)
        assertTrue("null" in last(r.clients.last()))
    }

    @Test fun `a shot is published now or never`() = runTest {
        val r = Rig(this, on)
        fun shots() = r.clients.flatMap { c -> c.published.filter { it.topic.endsWith("/shot") }.map { it.payload } }
        fun ended(id: String, at: Long = testScheduler.currentTime) = r.controller.noteShot(
            MqttCompletedShot(
                id = id, effects = ShotEffectsInput(ShotDisposition.Record, recordedHere = true, replay = false),
                completedAtMs = at, stopEstimated = false, stopByScaleButton = false,
            ),
        )
        advanceTimeBy(10_000)
        ended("mqtt-off")
        r.controller.start()
        runCurrent()
        ended("connected")
        runCurrent()
        // At once, and only once.
        assertEquals(listOf("connected"), shots())
        advanceTimeBy(5_000)
        assertEquals(listOf("connected"), shots())

        r.clients.single().events.onLost(null)
        val away = testScheduler.currentTime
        ended("broker-away")
        advanceTimeBy(5_000)
        assertEquals(2, r.clients.size)
        // Heard of only once the broker is back, as a recipe's shot can be.
        ended("ended-while-away", at = away)
        advanceTimeBy(5_000)
        assertEquals(listOf("connected"), shots())

        r.port.id = null
        ended("another-de1")
        runCurrent()
        r.port.id = "de1-a"
        r.port.holds = false
        ended("on-a-remote")
        runCurrent()
        r.port.holds = true
        ended("connected-again")
        runCurrent()
        assertEquals("connected-again", shots().last())
        assertEquals(2, shots().size, shots().toString())
    }

    @Test fun `a failure's message is never logged`() = runTest {
        val r = Rig(this, on)
        r.core.failWith = "refused for user crema with $password"
        r.controller.start()
        runCurrent()
        r.clients.forEach { it.events.onMessage("de1-a/power/set", "ON".toByteArray(), retained = false) }
        runCurrent()
        r.controller.update(remove = true) { it.copy(enabled = false) }
        runCurrent()
        assertTrue(r.port.lines.any { "IllegalStateException" in it }, r.port.lines.toString())
        for (line in r.port.lines) assertFalse(password in line || "refused for" in line, line)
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

    /** Another Crema connected to the DE1 and took the session (#1351). */
    private fun TestScope.takenOver(): Rig {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        r.port.id = null
        r.clients.single().events.onLost(0x8E)
        runCurrent()
        assertEquals(MqttWaiting.TakenOver, r.controller.waiting.value)
        assertEquals(MqttLinkStatus.Off, r.controller.link.status.value)
        r.clients.single().published.clear()
        return r
    }

    private fun TestScope.poll() {
        advanceTimeBy(mqttLink.idPollMs.toLong() + 1)
        runCurrent()
    }

    @Test fun `taken over, it waits for the DE1, then publishes again (#1351)`() = runTest {
        val r = takenOver()
        advanceTimeBy(600_000)
        runCurrent()
        assertEquals(1, r.clients.size)
        r.port.id = "de1-a"
        poll()
        assertEquals(2, r.clients.size)
        assertEquals("crema-de1-a", r.clients.last().options.clientId)
        assertNull(r.controller.waiting.value)
    }

    @Test fun `taken over, no settings change and no Reconnect connects (#1351)`() = runTest {
        val r = takenOver()
        r.controller.update { it.copy(publish = it.publish.copy(includeNames = !it.publish.includeNames)) }
        runCurrent()
        r.controller.reconnect()
        runCurrent()
        // Through a wait of another kind, too.
        r.controller.update { it.copy(host = "") }
        runCurrent()
        assertEquals(MqttWaiting.Address, r.controller.waiting.value)
        r.controller.connect(typed(password)) { it.copy(host = "other.local") }
        poll()
        assertEquals(MqttWaiting.TakenOver, r.controller.waiting.value)
        assertEquals(1, r.clients.size)
        r.port.id = "de1-a"
        poll()
        assertEquals("other.local", r.clients[1].options.host)
    }

    @Test fun `taken over, turning MQTT off leaves the other's entities alone (#1351)`() = runTest {
        val r = takenOver()
        r.controller.update(remove = true) { it.copy(enabled = false) }
        runCurrent()
        assertNull(r.controller.waiting.value)
        r.controller.update { it.copy(enabled = true) }
        poll()
        assertEquals(MqttWaiting.TakenOver, r.controller.waiting.value)
        assertEquals(emptyList(), r.clients.single().published)
        assertEquals(1, r.clients.size)
    }

    @Test fun `with the DE1 it takes its session back, and without it a lone device still retries (#1351)`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        for ((id, reason) in listOf("de1-a" to 0x8E, null to null, null to 0x8B)) {
            r.port.id = id
            val before = r.clients.size
            r.clients.last().events.onLost(reason)
            runCurrent()
            advanceTimeBy(60_000)
            runCurrent()
            assertEquals(before + 1, r.clients.size)
            assertNull(r.controller.waiting.value)
        }
    }

    @Test fun `erase all data turns it off and keeps nothing`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        assertEquals(emptyList(), r.controller.eraseStored())
        assertEquals(MqttShellSettings(), r.settingsStore.value)
        assertNull(r.secrets.value.password)
        assertEquals(MqttLinkStatus.Off, r.controller.link.status.value)
        val removed = r.clients.single().published.filter { it.topic == "de1-a/config" }
        assertEquals("", removed.last().payload, "nothing stays in Home Assistant")
    }

    @Test fun `the password is in no log line, status or published message`() = runTest {
        val r = Rig(this, on)
        r.controller.start()
        runCurrent()
        val c = r.clients.single()
        c.events.onMessage("de1-a/power/set", "ON".toByteArray(), retained = false)
        runCurrent()
        c.events.onLost(null)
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
