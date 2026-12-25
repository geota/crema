package coffee.crema.mqtt

import coffee.crema.core.MqttCommand
import coffee.crema.core.MqttCompletedShot
import coffee.crema.core.MqttInbound
import coffee.crema.core.MqttInputs
import coffee.crema.core.MqttMachine
import coffee.crema.core.MqttMemory
import coffee.crema.core.MqttMenus
import coffee.crema.core.MqttSettings
import coffee.crema.core.Publication
import coffee.crema.ui.CoreLane.Companion.failureLabel
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.atomic.AtomicBoolean

/*
 * The broker link (#827), the Android twin of the web's `link.svelte.ts`:
 * connect, publish what the core says, take commands, and retry. The core
 * (`de1-mqtt`, through [MqttCore]) decides every topic and payload; this
 * holds the connection, the timers and the credentials, which never reach
 * the core.
 *
 * Everything here runs on [dispatcher], one thread at a time: the client's
 * callbacks only post to it.
 *
 * A failure is logged by its class only ([failureLabel]): an exception's
 * message can carry what it failed on, the sign-in included.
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
     * The certificate the broker at [host] and [port] showed isn't trusted:
     * nothing was sent, and nothing more is tried until the user trusts
     * [fingerprint]. [trusted] is the one trusted before, if any
     * ("Certificate changed since you trusted it").
     */
    data class Untrusted(val host: String, val port: Int, val fingerprint: String, val trusted: String?) : MqttLinkStatus {
        val changed: Boolean get() = trusted != null
    }
}

/** The last command from the hub, for the status line. */
data class MqttLastCommand(val text: String, val atMs: Long, val refused: Boolean)

/** What the link needs from the session. */
interface MqttLinkHost {
    /** The machine and Crema now. */
    fun inputs(nowMs: Long): MqttInputs

    /** The device's model, firmware and Crema's version. */
    fun machine(): MqttMachine

    /** The profiles and recipes a hub can pick. */
    fun menus(): MqttMenus

    /**
     * Run a command the core let through. [authorized] holds while the
     * command may still be written (commands on, the same broker session);
     * the host checks it again just before the write, or as it makes a pick. Null when it ran, or
     * why it was refused.
     */
    suspend fun run(command: MqttCommand, authorized: () -> Boolean): String?

    /** This device is connected to the DE1 the topics name. */
    fun hasDe1(): Boolean

    /** Another Crema has the DE1 and took the session: the link is off, and stays off until it is started again. */
    fun takenOver()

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
    /** A clock that never jumps, for a message's age and a session's length (ms). */
    private val elapsed: () -> Long = android.os.SystemClock::elapsedRealtime,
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
    private var connectedAt = 0L

    /** When the session up now began, on the shots' (wall) clock. */
    private var connectedAtMs = 0L

    /** What the session up now has still to read. */
    private var inbox: Channel<Message>? = null

    private class Message(val topic: String, val payload: ByteArray, val retained: Boolean, val arrivedAt: Long)

    /** Bumped at each connect. */
    @Volatile private var sessionCount = 0

    @Volatile private var sessionUp = false

    /**
     * When this start's broker was first reached, on the link's clock; null
     * before. A reconnect to the same broker keeps it, a new start doesn't.
     */
    @Volatile var reachedAtMs: Long? = null
        private set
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
        reachedAtMs = null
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
        reachedAtMs = null
        config = null
        _status.value = MqttLinkStatus.Off
        if (c == null || cfg == null) return@withContext
        try {
            if (remove && cfg.settings.discovery) core.discoveryRemoval(cfg.settings, cfg.machineId).forEach(c::publish)
            c.publish(core.will(cfg.settings, cfg.machineId))
        } catch (e: Exception) {
            host.log("MQTT: couldn't say goodbye (${failureLabel(e)})")
        }
        runCatching { c.disconnect() }
    }

    /**
     * Give up a connect under way, or the wait for the next one, at once: its
     * settings no longer hold, so a CONNACK that still comes publishes
     * nothing. A session that is up stays, for [stop] or [start] to end.
     */
    suspend fun abandonConnect() = withContext(dispatcher) {
        if (connected || config == null) return@withContext
        close()
        _status.value = MqttLinkStatus.Off
    }

    /**
     * Publish a shot that just finished, now or never: one that finished
     * while the broker was away is dropped, also when it is heard of only
     * once the broker is back.
     */
    suspend fun publishShot(shot: MqttCompletedShot) = withContext(dispatcher) {
        val c = client ?: return@withContext
        val cfg = config ?: return@withContext
        if (connected && sessionUp && shot.completedAtMs >= connectedAtMs) publishDiff(c, cfg, shot)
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
        // Closed, not cancelled: a command at its write runs on, to withdraw
        // its power request. What still waits is dropped unread.
        inbox?.close()
        inbox = null
        val c = client
        client = null
        c?.close()
    }

    private suspend fun open() {
        val cfg = config ?: return
        val gen = ++generation
        _status.value = MqttLinkStatus.Connecting
        val messages = Channel<Message>(INBOX)
        val c: MqttClientPort
        try {
            val will = core.will(cfg.settings, cfg.machineId)
            c = connector.create(
                MqttClientOptions(
                    host = cfg.host,
                    port = cfg.port,
                    tls = cfg.tls,
                    clientId = core.clientId(cfg.machineId),
                    username = cfg.username,
                    password = cfg.password,
                    keepAliveS = mqttLink.keepAliveS.toInt(),
                    will = will,
                    maxPacket = mqttLink.maxPacket.toInt(),
                ),
                events(gen, messages),
            )
        } catch (e: Exception) {
            host.log("MQTT: couldn't start the client (${failureLabel(e)})")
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
        // Given up meanwhile ([abandonConnect], [closeNow]): nothing goes out.
        if (gen != generation || client !== c) {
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
                    _status.value = MqttLinkStatus.Untrusted(cfg.host, cfg.port, failure.fingerprint.orEmpty(), cfg.tls?.trustedFingerprint)
                    host.log(if (changed) "MQTT: the broker's certificate changed since it was trusted" else "MQTT: the broker's certificate isn't trusted yet")
                }
            }
            return
        }
        connected = true
        sessionCount++
        if (reachedAtMs == null) reachedAtMs = now()
        sessionUp = true
        connectedAt = elapsed()
        connectedAtMs = now()
        inbox = messages
        onConnected(c, cfg, gen)
        // One at a time, in the order they came.
        scope.launch(dispatcher) {
            for (m in messages) if (gen == generation && client === c && connected) onMessage(c, cfg, m)
        }
    }

    private fun events(gen: Int, messages: Channel<Message>) = object : MqttClientEvents {
        private val dropped = AtomicBoolean(false)

        override fun onMessage(topic: String, payload: ByteArray, retained: Boolean) {
            // Past the core's cap only the length matters: at most one byte
            // more crosses the bridge, for the core to refuse unread.
            val cap = mqttLink.maxPayload.toInt() + 1
            val bytes = if (payload.size > cap) payload.copyOf(cap) else payload
            val sent = messages.trySend(Message(topic, bytes, retained, elapsed()))
            // Said once a session: a flood mustn't fill the event log too.
            if (sent.isFailure && !sent.isClosed && dropped.compareAndSet(false, true)) {
                host.log("MQTT: too many messages at once, some were dropped")
            }
        }

        override fun onLost(reason: Int?) {
            // The session ends now, not when the dispatcher gets to it.
            sessionUp = false
            scope.launch(dispatcher) {
                if (gen != generation) return@launch
                val c = client
                if (connected && elapsed() - connectedAt >= mqttLink.stableSessionS.toLong() * 1000L) attempt = 0
                connected = false
                tickJob?.cancel()
                tickJob = null
                messages.close()
                inbox = null
                client = null
                c?.close()
                retry(gen, MqttRetryReason.Unreachable, dropReason = reason)
            }
        }
    }

    /** Connect again after a wait, or stay off when another Crema publishes (#1351). [dropReason]: the broker's, if it gave one. */
    private fun retry(gen: Int, reason: MqttRetryReason, dropReason: Int? = null) {
        val delayS = core.afterDropS(dropReason, host.hasDe1(), attempt++)
        if (delayS == null) {
            config = null
            _status.value = MqttLinkStatus.Off
            host.log("MQTT: ${mqttLink.anotherPublishes}")
            host.takenOver()
            return
        }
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
            host.log("MQTT: couldn't publish (${failureLabel(e)})")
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
        val menus = host.menus()
        discoveryKey = discoveryKeyOf(cfg, machine, menus)
        val set = if (cfg.settings.discovery) core.discovery(cfg.settings, cfg.machineId, machine, menus)
        else core.discoveryRemoval(cfg.settings, cfg.machineId)
        set.forEach(c::publish)
        return set.count { it.payload.isNotEmpty() }
    }

    private fun discoveryKeyOf(cfg: MqttLinkConfig, machine: MqttMachine, menus: MqttMenus) =
        "${cfg.settings}|${cfg.machineId}|$machine|$menus"

    private fun publishDiff(c: MqttClientPort, cfg: MqttLinkConfig, completedShot: MqttCompletedShot? = null) {
        try {
            if (cfg.settings.discovery && discoveryKeyOf(cfg, host.machine(), host.menus()) != discoveryKey) {
                // The DE1's model or firmware changed, or what a hub can pick did.
                val entities = publishDiscovery(c, cfg)
                if (_status.value is MqttLinkStatus.Connected) _status.value = MqttLinkStatus.Connected(entities)
            }
            val out = core.publications(cfg.settings, cfg.machineId, memory, host.inputs(now()).copy(completedShot = completedShot))
            memory = out.memory
            out.publications.forEach(c::publish)
        } catch (e: Exception) {
            host.log("MQTT: couldn't publish (${failureLabel(e)})")
        }
    }

    private suspend fun onMessage(c: MqttClientPort, cfg: MqttLinkConfig, message: Message) {
        val topic = message.topic
        val inbound = try {
            core.parse(cfg.settings, cfg.machineId, host.inputs(now()), host.menus(), topic, message.payload, message.retained)
        } catch (e: Exception) {
            host.log("MQTT: couldn't read a message (${failureLabel(e)})")
            return
        }
        when (inbound) {
            is MqttInbound.Run -> {
                val command = inbound.content.command
                val what = commandText(command)
                val session = this.session
                val authorized = { session != null && this.session == session && config === cfg && cfg.settings.commands }
                val refusal = try {
                    if (elapsed() - message.arrivedAt > MAX_WAIT_MS) TOO_LATE else host.run(command, authorized)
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
                    core.refused(cfg.settings, cfg.machineId, topic, refusal).forEach { if (client === c) c.publish(it) }
                } catch (e: Exception) {
                    host.log("MQTT: couldn't publish (${failureLabel(e)})")
                }
            }
            is MqttInbound.Refused -> {
                _lastCommand.value = MqttLastCommand("refused: ${inbound.content.reason}", now(), refused = true)
                host.log("MQTT: refused a command (${inbound.content.reason})")
                inbound.content.publications.forEach(c::publish)
            }
            is MqttInbound.Ignored -> host.log("MQTT: ${inbound.content.reason}")
            MqttInbound.HomeAssistantOnline -> try {
                // Home Assistant restarted: announce again, and the state with it.
                publishDiscovery(c, cfg)
                memory = MqttMemory(shotId = memory.shotId, machineError = memory.machineError)
                publishDiff(c, cfg)
            } catch (e: Exception) {
                host.log("MQTT: couldn't publish (${failureLabel(e)})")
            }
            MqttInbound.Unchanged, MqttInbound.NotOurs -> {}
        }
    }

    companion object {
        /** How often the core's diff runs while connected. */
        const val TICK_MS = 1000L

        /** How many messages wait their turn; more are dropped. A hub sends one at a time. */
        const val INBOX = 16

        /** How long a command may wait its turn: later, the DE1 may no longer be as the hub saw it. */
        const val MAX_WAIT_MS = 5_000L
        const val TOO_LATE = "It waited too long"

        /** What the hub asked, in a few words. */
        fun commandText(command: MqttCommand): String = when (command) {
            MqttCommand.WakeIfAsleep -> "power ON"
            MqttCommand.SleepIfIdle -> "power OFF"
            is MqttCommand.SelectProfile -> "profile pick"
            is MqttCommand.ArmRecipe -> "recipe pick"
        }
    }
}
