package coffee.crema.mqtt

import coffee.crema.core.MqttCommand
import coffee.crema.core.MqttInbound
import coffee.crema.core.MqttInputs
import coffee.crema.core.MqttMachine
import coffee.crema.core.MqttMemory
import coffee.crema.core.MqttPinnedProfile
import coffee.crema.core.MqttSettings
import coffee.crema.core.Publication
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/*
 * The broker link (#827), the Android twin of the web's `link.svelte.ts`:
 * connect, publish what the core says, take commands, and retry. The core
 * (`de1-mqtt`, through [MqttCore]) decides every topic and payload; this
 * holds the connection, the timers and the credentials, which never reach
 * the core.
 *
 * Everything here runs on [dispatcher], one thread at a time: the client's
 * callbacks only post to it.
 */

/** Why the link waits to retry, or stopped. */
enum class MqttRetryReason { Unreachable, WrongPassword }

sealed interface MqttLinkStatus {
    data object Off : MqttLinkStatus

    data object Connecting : MqttLinkStatus

    data class Connected(val entities: Int) : MqttLinkStatus

    /** `atMs`: when the next try starts, on the link's clock. */
    data class Retrying(val reason: MqttRetryReason, val inS: Int, val atMs: Long) : MqttLinkStatus

    /**
     * The broker's certificate isn't trusted: nothing more is tried until the
     * user trusts [fingerprint] (`changed`: a different one was trusted
     * before, "Certificate changed since you trusted it").
     */
    data class Untrusted(val fingerprint: String, val changed: Boolean) : MqttLinkStatus
}

/** The last command from the hub, for the status line. */
data class MqttLastCommand(val text: String, val atMs: Long, val refused: Boolean)

/** What the link needs from the session. */
interface MqttLinkHost {
    /** The machine and Crema now. */
    fun inputs(nowMs: Long): MqttInputs

    /** The profiles the select lists. */
    fun pinned(): List<MqttPinnedProfile>

    /** The device's model, firmware and Crema's version. */
    fun machine(): MqttMachine

    /**
     * Run a command the core let through. [authorized] holds while the
     * command may still be written (commands on, the same broker session);
     * the host checks it again just before the write. Null when it ran, or
     * why it was refused.
     */
    suspend fun run(command: MqttCommand, authorized: () -> Boolean): String?

    /** A line for the event log. Never a username or password. */
    fun log(line: String)
}

/** What the link connects with. The password is the shell's alone. */
class MqttLinkConfig(
    val host: String,
    val port: Int,
    val tls: MqttTls?,
    val username: String?,
    val password: String?,
    val settings: MqttSettings,
    val machineId: String,
) {
    /** Never the password. */
    override fun toString(): String = "MqttLinkConfig($host:$port, tls=${tls != null}, machine=$machineId)"
}

class MqttLink(
    private val scope: CoroutineScope,
    private val dispatcher: CoroutineDispatcher,
    private val connector: MqttConnector,
    private val host: MqttLinkHost,
    private val core: MqttCoreBridges = MqttCore,
    private val now: () -> Long = System::currentTimeMillis,
) {
    private val _status = MutableStateFlow<MqttLinkStatus>(MqttLinkStatus.Off)
    val status: StateFlow<MqttLinkStatus> = _status.asStateFlow()

    private val _lastCommand = MutableStateFlow<MqttLastCommand?>(null)
    val lastCommand: StateFlow<MqttLastCommand?> = _lastCommand.asStateFlow()

    private var config: MqttLinkConfig? = null
    private var client: MqttClientPort? = null

    /** Bumped by every open and stop: a callback from an older client does nothing. */
    private var generation = 0
    private var attempt = 0
    private var connected = false

    /** Bumped at each connect. */
    @Volatile private var sessionCount = 0

    @Volatile private var sessionUp = false
    private var retryJob: Job? = null
    private var tickJob: Job? = null
    private var memory = MqttMemory()

    /** The discovery request last published, to republish when it changes. */
    private var discoveryKey = ""

    /**
     * The broker session now up, or null with none: a command's authority
     * lasts only while the session it came on does, so a drop and reconnect
     * ends it too. Read from any thread.
     */
    val session: Int? get() = if (sessionUp) sessionCount else null

    /** Connect with [config], replacing any connection. */
    suspend fun start(config: MqttLinkConfig) = withContext(dispatcher) {
        close()
        this@MqttLink.config = config
        attempt = 0
        open()
    }

    /**
     * Disconnect. Crema reads offline at once (the will fires only on a lost
     * connection). [remove]: take the entities out of Home Assistant too
     * (turning MQTT off), not just mark them unavailable.
     */
    suspend fun stop(remove: Boolean) = withContext(dispatcher) {
        val c = if (connected) client else null
        val cfg = config
        if (c != null) client = null
        close()
        config = null
        _status.value = MqttLinkStatus.Off
        if (c == null || cfg == null) return@withContext
        try {
            if (remove && cfg.settings.discovery) core.discoveryRemoval(cfg.settings, cfg.machineId).forEach(c::publish)
            c.publish(core.will(cfg.settings, cfg.machineId))
        } catch (e: Exception) {
            host.log("MQTT: couldn't say goodbye (${words(e)})")
        }
        runCatching { c.disconnect() }
    }

    /**
     * The session ends (its scope is gone): drop the connection now, from
     * any thread. The broker publishes the will.
     */
    fun closeNow() {
        sessionUp = false
        val c = client
        client = null
        runCatching { c?.close() }
    }

    /** Drop the client and the timers without a word to the broker. */
    private fun close() {
        generation++
        connected = false
        sessionUp = false
        retryJob?.cancel()
        tickJob?.cancel()
        retryJob = null
        tickJob = null
        val c = client
        client = null
        c?.close()
    }

    private suspend fun open() {
        val cfg = config ?: return
        val gen = ++generation
        _status.value = MqttLinkStatus.Connecting
        val c: MqttClientPort
        try {
            val will = core.will(cfg.settings, cfg.machineId)
            c = connector.create(
                MqttClientOptions(
                    host = cfg.host,
                    port = cfg.port,
                    tls = cfg.tls,
                    // Fixed per DE1: a reconnect takes over a half-open session
                    // instead of leaving it to publish "offline" after this one.
                    clientId = "crema-${cfg.machineId}",
                    username = cfg.username,
                    password = cfg.password,
                    keepAliveS = KEEP_ALIVE_S,
                    will = will,
                    maxPacket = MAX_PACKET,
                ),
                events(gen),
            )
        } catch (e: Exception) {
            host.log("MQTT: couldn't start the client (${words(e)})")
            retry(gen, MqttRetryReason.Unreachable)
            return
        }
        client = c
        val failure = try {
            c.connect()
            null
        } catch (e: MqttConnectException) {
            e
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            MqttConnectException(MqttFailure.Unreachable, cause = e)
        }
        if (gen != generation) {
            c.close()
            return
        }
        if (failure != null) {
            client = null
            c.close()
            when (failure.failure) {
                MqttFailure.WrongPassword -> retry(gen, MqttRetryReason.WrongPassword)
                MqttFailure.Unreachable -> retry(gen, MqttRetryReason.Unreachable)
                MqttFailure.CertificateUntrusted, MqttFailure.CertificateChanged -> {
                    val changed = failure.failure == MqttFailure.CertificateChanged
                    _status.value = MqttLinkStatus.Untrusted(failure.fingerprint.orEmpty(), changed)
                    host.log(if (changed) "MQTT: the broker's certificate changed since it was trusted" else "MQTT: the broker's certificate isn't trusted yet")
                }
            }
            return
        }
        connected = true
        sessionCount++
        sessionUp = true
        attempt = 0
        onConnected(c, cfg, gen)
    }

    private fun events(gen: Int) = object : MqttClientEvents {
        override fun onMessage(topic: String, payload: ByteArray, retained: Boolean) {
            // Past the core's cap only the length matters: at most one byte
            // more crosses the bridge, for the core to refuse unread.
            val bytes = if (payload.size > MAX_PAYLOAD + 1) payload.copyOf(MAX_PAYLOAD + 1) else payload
            scope.launch(dispatcher) {
                val c = client
                val cfg = config
                if (gen != generation || c == null || cfg == null || !connected) return@launch
                onMessage(c, cfg, topic, bytes, retained)
            }
        }

        override fun onLost() {
            // The session ends now, not when the dispatcher gets to it.
            sessionUp = false
            scope.launch(dispatcher) {
                if (gen != generation) return@launch
                val c = client
                connected = false
                tickJob?.cancel()
                tickJob = null
                client = null
                c?.close()
                retry(gen, MqttRetryReason.Unreachable)
            }
        }
    }

    private fun retry(gen: Int, reason: MqttRetryReason) {
        val delayS = retryDelayS(attempt++)
        _status.value = MqttLinkStatus.Retrying(reason, delayS, now() + delayS * 1000L)
        host.log(
            if (reason == MqttRetryReason.WrongPassword) "MQTT: the broker refused the sign-in"
            else "MQTT: can't reach the broker, retrying in $delayS s",
        )
        retryJob = scope.launch(dispatcher) {
            delay(delayS * 1000L)
            if (gen == generation) open()
        }
    }

    private fun onConnected(c: MqttClientPort, cfg: MqttLinkConfig, gen: Int) {
        try {
            c.publish(core.online(cfg.settings, cfg.machineId))
            val entities = publishDiscovery(c, cfg)
            // Retain Handling 2 (the client's subscribe): the broker sends
            // nothing stored at subscribe. A command topic's stored message
            // would be a stale command; Home Assistant's status needs none,
            // as discovery was just published.
            val topics = core.subscriptions(cfg.settings, cfg.machineId)
            if (topics.isNotEmpty()) c.subscribe(topics)
            _status.value = MqttLinkStatus.Connected(entities)
            host.log("MQTT: connected, $entities entities published")
        } catch (e: Exception) {
            host.log("MQTT: couldn't publish (${words(e)})")
        }
        // The state goes out at once, then on the core's throttle. The shot
        // and the error already announced stay announced.
        memory = MqttMemory(shotId = memory.shotId, machineError = memory.machineError)
        publishDiff(c, cfg)
        tickJob = scope.launch(dispatcher) {
            while (isActive) {
                delay(TICK_MS)
                if (gen != generation || client !== c || !connected) break
                publishDiff(c, cfg)
            }
        }
    }

    /** The discovery set (or its removal with discovery off). The entity count. */
    private fun publishDiscovery(c: MqttClientPort, cfg: MqttLinkConfig): Int {
        val machine = host.machine()
        val pinned = host.pinned()
        discoveryKey = discoveryKeyOf(cfg, machine, pinned)
        val set = if (cfg.settings.discovery) core.discovery(cfg.settings, cfg.machineId, machine, pinned)
        else core.discoveryRemoval(cfg.settings, cfg.machineId)
        set.forEach(c::publish)
        return set.count { it.payload.isNotEmpty() }
    }

    private fun discoveryKeyOf(cfg: MqttLinkConfig, machine: MqttMachine, pinned: List<MqttPinnedProfile>) =
        "${cfg.settings}|${cfg.machineId}|$machine|$pinned"

    private fun publishDiff(c: MqttClientPort, cfg: MqttLinkConfig) {
        try {
            if (cfg.settings.discovery && discoveryKeyOf(cfg, host.machine(), host.pinned()) != discoveryKey) {
                // A pin, a rename or the DE1's firmware changed: the select's options move.
                val entities = publishDiscovery(c, cfg)
                if (_status.value is MqttLinkStatus.Connected) _status.value = MqttLinkStatus.Connected(entities)
            }
            val out = core.publications(cfg.settings, cfg.machineId, memory, host.inputs(now()))
            memory = out.memory
            out.publications.forEach(c::publish)
        } catch (e: Exception) {
            host.log("MQTT: couldn't publish (${words(e)})")
        }
    }

    private suspend fun onMessage(c: MqttClientPort, cfg: MqttLinkConfig, topic: String, payload: ByteArray, retained: Boolean) {
        val pinned = host.pinned()
        val inbound = try {
            core.parse(cfg.settings, cfg.machineId, host.inputs(now()), pinned, topic, payload, retained)
        } catch (e: Exception) {
            host.log("MQTT: couldn't read a message (${words(e)})")
            return
        }
        when (inbound) {
            is MqttInbound.Run -> {
                val command = inbound.content.command
                val what = commandText(command, pinned)
                val session = this.session
                val authorized = { session != null && this.session == session && config === cfg && cfg.settings.commands }
                val refusal = try {
                    host.run(command, authorized)
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (e: Exception) {
                    "Couldn't reach the DE1"
                }
                if (refusal == null) {
                    _lastCommand.value = MqttLastCommand(what, now(), refused = false)
                    host.log("MQTT: $what from your hub")
                    return
                }
                _lastCommand.value = MqttLastCommand("$what refused: $refusal", now(), refused = true)
                host.log("MQTT: refused $what ($refusal)")
                try {
                    core.refused(cfg.settings, cfg.machineId, topic, refusal)?.let { if (client === c) c.publish(it) }
                } catch (e: Exception) {
                    host.log("MQTT: couldn't publish (${words(e)})")
                }
            }
            is MqttInbound.Refused -> {
                _lastCommand.value = MqttLastCommand("refused: ${inbound.content.reason}", now(), refused = true)
                host.log("MQTT: refused a command (${inbound.content.reason})")
                c.publish(inbound.content.publication)
            }
            is MqttInbound.Ignored -> host.log("MQTT: ${inbound.content.reason}")
            MqttInbound.HomeAssistantOnline -> try {
                // Home Assistant restarted: announce again, and the state with it.
                publishDiscovery(c, cfg)
                memory = MqttMemory(shotId = memory.shotId, machineError = memory.machineError)
                publishDiff(c, cfg)
            } catch (e: Exception) {
                host.log("MQTT: couldn't publish (${words(e)})")
            }
            MqttInbound.Unchanged, MqttInbound.NotOurs -> {}
        }
    }

    companion object {
        const val FIRST_RETRY_S = 2
        const val MAX_RETRY_S = 60
        const val KEEP_ALIVE_S = 30

        /** The longest payload the core reads (`de1_mqtt::MAX_PAYLOAD`); longer is refused unread. */
        const val MAX_PAYLOAD = 256

        /** The largest packet the broker may send this client (MQTT 5): commands are tiny. */
        const val MAX_PACKET = 4096

        /** How often the core's diff runs while connected. */
        const val TICK_MS = 1000L

        /** The delay before retry number [attempt] (0-based), seconds. */
        fun retryDelayS(attempt: Int): Int = minOf(MAX_RETRY_S, FIRST_RETRY_S shl minOf(attempt, 10))

        /** What the hub asked, in a few words. */
        fun commandText(command: MqttCommand, pinned: List<MqttPinnedProfile>): String = when (command) {
            MqttCommand.WakeIfAsleep -> "power ON"
            MqttCommand.SleepIfIdle -> "power OFF"
            is MqttCommand.SelectProfile -> {
                val id = command.content.id
                "profile ${pinned.firstOrNull { it.id == id }?.name ?: id}"
            }
        }

        private fun words(e: Throwable): String = e.message ?: e.javaClass.simpleName
    }
}
