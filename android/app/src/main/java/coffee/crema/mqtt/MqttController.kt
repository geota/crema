package coffee.crema.mqtt

import coffee.crema.core.MqttCommand
import coffee.crema.core.MqttCompletedShot
import coffee.crema.core.MqttInputs
import coffee.crema.core.MqttLastShot
import coffee.crema.core.MqttMachine
import coffee.crema.core.MqttMenus
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** The last shot this device recorded, and when it finished (wall clock). */
data class MqttRecordedShot(val completedAtMs: Long, val shot: MqttLastShot)

/** What the session tells MQTT (the app's [MqttSessionPort] reads the VM). */
interface MqttSessionPort {
    /** Whether this device holds the DE1: not a remote of a hub, not a replay. */
    fun holdsDe1(): Boolean

    /** The connected DE1's id for the topics, or null until it said which (or none is connected). */
    fun machineId(): String?

    /** The machine and Crema now; [bound] false reads the DE1 as disconnected. [lastShot]: the one to publish. */
    fun inputs(nowMs: Long, bound: Boolean, lastShot: MqttLastShot?): MqttInputs

    /** The last shot recorded here, whatever MQTT was doing then. */
    fun lastShot(): MqttRecordedShot?

    /** The connected DE1's model and firmware, and Crema's version. */
    fun machine(): MqttMachine

    /** The pinned profiles and recipes, in the order Brew lists them: the only ones a hub can pick. */
    fun menus(): MqttMenus

    /**
     * Pick profile [id] for a hub, as the core allows it: null once it is
     * what Brew shows, or why not. [authorized] is asked in the same turn as
     * the pick. It starts and arms nothing.
     */
    suspend fun pickProfile(id: String, authorized: () -> Boolean): String?

    /**
     * Arm recipe [id] for a hub and show it on Brew: null once it is armed,
     * or why not. [authorized] is asked in the same turn as the arm. It
     * starts nothing (recipes-unified M5).
     */
    suspend fun armRecipe(id: String, authorized: () -> Boolean): String?

    /** A line for the event log. Never a username or password. */
    fun log(line: String)
}

/** The password the setup's Connect goes with. */
sealed interface MqttPasswordChoice {
    data object None : MqttPasswordChoice

    /** The one already kept, if it may go to this broker. */
    data object Kept : MqttPasswordChoice

    // Plain classes: a password never prints.
    class Typed(val text: String) : MqttPasswordChoice

    class Made(val text: String) : MqttPasswordChoice
}

sealed interface MqttConnectResult {
    data class Connecting(val commandsWentOff: Boolean) : MqttConnectResult

    /** The kept or shown password isn't this broker's. */
    data object NoPassword : MqttConnectResult

    data object NotStored : MqttConnectResult
}

/** Why the link isn't running although MQTT is on. */
enum class MqttWaiting { Address, Password, De1, Remote, TakenOver }

/**
 * This device's MQTT (#827): it reads the settings and the password, works
 * out the DE1's id, and starts or stops the [MqttLink]. It lives in the
 * Application-owned session, so it also publishes during a headless window.
 *
 * Authority (as on web, #828): a command may be written only while MQTT is
 * on, commands are on, the link's config and broker session are the ones it
 * came on, and the connected DE1 is the one the topics name. The power
 * write checks it once more at its turn on the GATT lane ([MqttPower]).
 *
 * Settings fail closed: the ones in memory decide, at once, whatever became
 * of their save ([MqttHeldOff] keeps a failed "off" for the next load).
 *
 * A profile or recipe pick needs that authority when it is made
 * ([MqttSessionPort.pickProfile], [MqttSessionPort.armRecipe]).
 * It then stands, also when commands go off before its upload (X69).
 */
class MqttController internal constructor(
    private val scope: CoroutineScope,
    private val dispatcher: CoroutineDispatcher,
    private val port: MqttSessionPort,
    private val power: MqttPower,
    private val settingsStore: MqttShellSettingsStore,
    private val secretStore: MqttSecretStore,
    connector: MqttConnector,
    core: MqttCoreBridges = MqttCore,
    private val now: () -> Long = System::currentTimeMillis,
    elapsed: () -> Long = android.os.SystemClock::elapsedRealtime,
    private val idPollMs: Long = mqttLink.idPollMs.toLong(),
) {
    private val _settings = MutableStateFlow(MqttShellSettings())
    val settings: StateFlow<MqttShellSettings> = _settings.asStateFlow()

    private val _waiting = MutableStateFlow<MqttWaiting?>(null)
    val waiting: StateFlow<MqttWaiting?> = _waiting.asStateFlow()

    /** The kept password was lost (the key is gone): "Sign in again". */
    private val _passwordLost = MutableStateFlow(false)
    val passwordLost: StateFlow<Boolean> = _passwordLost.asStateFlow()

    private var secret = MqttSecret()

    /** Counts the starts the user asked for: each restarts the link, so a new password does without sitting in [running]. */
    @Volatile private var startRevision = 0
    private val loaded = CompletableDeferred<Unit>()
    private val saveLock = Mutex()

    /** Orders the password's writes, apart from [applyLock]: showing a new one doesn't wait for a connect. */
    private val secretLock = Mutex()

    /** The id the link runs with: the DE1 it was started for. */
    @Volatile private var machineId: String? = null
    private var machine: MqttMachine? = null

    /**
     * Another Crema has the DE1 and publishes it (#1351): this device connects
     * to the broker again only once it has a DE1, whatever is changed meanwhile.
     */
    @Volatile private var yielded = false

    /** The config the link runs with, without the password, to restart only on a change. */
    @Volatile private var running: String = ""
    private val applyLock = Mutex()
    private var idPoll: Job? = null

    val link: MqttLink = MqttLink(scope, dispatcher, connector, host(), core, now, elapsed)

    /** Load the settings and the password, then start if MQTT is on. */
    fun start() {
        scope.launch(dispatcher) {
            applyLock.withLock {
                _settings.value = settingsStore.load()
                secret = secretStore.load()
                _passwordLost.value = secret.lost
                loaded.complete(Unit)
            }
            apply()
        }
    }

    /** Change the settings (the page's rows), save them, and apply. [remove]: on turning off, take the entities out of Home Assistant. */
    fun update(remove: Boolean = false, change: (MqttShellSettings) -> MqttShellSettings) {
        scope.launch(dispatcher) { updateNow(remove, change) }
    }

    /** Whether the settings were saved. */
    private suspend fun updateNow(remove: Boolean = false, change: (MqttShellSettings) -> MqttShellSettings): Boolean {
        loaded.await()
        // In force before anything that waits: a connect under way holds
        // the apply lock, and "off" mustn't queue behind it.
        val next = _settings.updateAndGet { change(it).following(it) }
        // Nor may that connect still publish what these no longer allow.
        if (!next.enabled || machineId?.let { configKey(next, it) } != running) link.abandonConnect()
        // The settings as they are by then: a later save never lands first.
        val saved = saveLock.withLock { settingsStore.save(_settings.value) }
        if (!saved) port.log("MQTT: couldn't save the settings")
        apply(remove = remove && !next.enabled)
        return saved
    }

    /** Whether the settings are read: until then [settings] holds the defaults. */
    val isLoaded: Boolean get() = loaded.isCompleted

    suspend fun awaitLoaded() = loaded.await()

    /**
     * A backup's settings, over this device's (#1296): MQTT goes off and
     * nothing connects ([restoredOver]). A password kept for another kind of
     * sign-in is forgotten, as in the setup: it isn't this one's. False when
     * something couldn't be stored.
     */
    suspend fun restore(backup: MqttShellSettings): Boolean = withContext(dispatcher) {
        loaded.await()
        val was = _settings.value.signIn
        val saved = updateNow { backup.restoredOver(it) }
        (_settings.value.signIn == was || keep(MqttSecret())) && saved
    }

    /**
     * The setup's Connect: the broker and sign-in [change] names are the ones
     * the user confirmed, so the password is kept (sealed) for that broker,
     * MQTT goes on, and the link starts again even if nothing else changed.
     * Nothing changes unless this returns [MqttConnectResult.Connecting].
     */
    suspend fun connect(password: MqttPasswordChoice, change: (MqttShellSettings) -> MqttShellSettings): MqttConnectResult = withContext(dispatcher) {
        loaded.await()
        val was = _settings.value
        val next = change(was).following(was)
        val text = when (password) {
            MqttPasswordChoice.None -> null
            MqttPasswordChoice.Kept -> carriedPassword(next.signIn, next.broker) ?: return@withContext MqttConnectResult.NoPassword
            is MqttPasswordChoice.Typed -> password.text
            // Shown in the setup: the one waiting, or the one this broker already has.
            is MqttPasswordChoice.Made -> password.text
                .takeIf { it == secret.pending || it == carriedPassword(next.signIn, next.broker) }
                ?: return@withContext MqttConnectResult.NoPassword
        }
        if (!keep(if (text == null) MqttSecret() else MqttSecret(password = text, broker = next.broker))) return@withContext MqttConnectResult.NotStored
        startRevision++
        update { change(it).copy(enabled = true) }
        MqttConnectResult.Connecting(commandsWentOff = was.publish.commands && !next.publish.commands)
    }

    /**
     * Trust the certificate [question] shows, for its broker only, and connect
     * again. Nothing is saved once the question is closed: MQTT went off or
     * was erased, or the broker, or what it shows, changed meanwhile.
     */
    fun trust(question: MqttLinkStatus.Untrusted) {
        scope.launch(dispatcher) {
            if (link.status.value !== question) return@launch
            val open = { s: MqttShellSettings -> s.enabled && s.tls && s.broker.host == question.host && s.port == question.port }
            if (!open(_settings.value)) return@launch
            updateNow { if (open(it)) it.copy(trusted = MqttTrust(question.host, question.port, question.fingerprint)) else it }
        }
    }

    /** Try the broker again now, from the start. */
    fun reconnect() {
        scope.launch(dispatcher) {
            startRevision++
            apply()
        }
    }

    /** The kept password, for the setup to offer at [broker] with [signIn]; null when it has to be typed or made again. */
    suspend fun keptPassword(signIn: MqttSignIn, broker: MqttBroker): String? = withContext(dispatcher) {
        loaded.await()
        carriedPassword(signIn, broker)
    }

    /** One made by Crema isn't the user's own, nor the other way round. */
    private fun carriedPassword(signIn: MqttSignIn, broker: MqttBroker): String? =
        if (signIn == _settings.value.signIn) secret.carriedTo(broker) else null

    /**
     * The password Crema made for the setup, until Connect confirms it: the
     * one shown before, or a new one ([fresh]). The one in use stays in use.
     */
    suspend fun madePassword(fresh: Boolean, make: () -> String): String = withContext(dispatcher) {
        loaded.await()
        secret.pending?.takeUnless { fresh } ?: make().also { made ->
            // Not stored: still shown and usable, but forgotten if Crema stops first.
            if (!keep(secret.copy(pending = made))) {
                secret = secret.copy(pending = made)
                port.log("MQTT: couldn't store the new password")
            }
        }
    }

    /** Store [next] and use it from now on. False, and unchanged, when it couldn't be stored. */
    private suspend fun keep(next: MqttSecret): Boolean = secretLock.withLock {
        secretStore.save(next).also { saved ->
            if (saved) {
                secret = next
                _passwordLost.value = next.lost
            }
        }
    }

    /** Bring the link in line with the settings, the password and the DE1. */
    suspend fun apply(remove: Boolean = false) = applyLock.withLock {
        if (!loaded.isCompleted) return@withLock
        val s = _settings.value
        if (!s.enabled) {
            _waiting.value = null
            stopPolling()
            if (running.isNotEmpty() || link.status.value != MqttLinkStatus.Off) link.stop(remove)
            running = ""
            return@withLock
        }
        if (!port.holdsDe1()) return@withLock wait(MqttWaiting.Remote)
        if (s.host.isBlank()) return@withLock wait(MqttWaiting.Address)
        val password = if (s.signIn == MqttSignIn.None) null else secret.passwordFor(s.broker)
        if (s.signIn != MqttSignIn.None && password == null) return@withLock wait(MqttWaiting.Password)
        // The connected DE1's id; with none connected, the last one's, for
        // its availability only ([bound] keeps its commands and numbers out).
        val id = port.machineId() ?: machineId
        pollForId()
        if (id == null) return@withLock wait(MqttWaiting.De1)
        if (port.machineId() != null) yielded = false
        if (yielded) return@withLock wait(MqttWaiting.TakenOver)
        if (id != machineId) machine = null
        machineId = id
        _waiting.value = null
        val key = configKey(s, id)
        if (key == running && link.status.value != MqttLinkStatus.Off) return@withLock
        running = key
        link.start(
            MqttLinkConfig(
                host = s.broker.host,
                port = s.port,
                tls = if (s.tls) MqttTls(s.trustedFingerprint) else null,
                username = s.signInUsername,
                password = password,
                settings = s.publish,
                machineId = id,
            ),
        )
    }

    /** What a running link was started with, without the password: another one restarts it. */
    private fun configKey(s: MqttShellSettings, id: String): String =
        listOf(s.broker, s.trustedFingerprint, s.signIn, s.signInUsername, startRevision, s.publish, id).toString()

    /** Stop for good (the session ends): Crema reads offline at once. */
    suspend fun stop() {
        applyLock.withLock {
            stopPolling()
            link.stop(remove = false)
            running = ""
        }
    }

    /** Erase all data: off, nothing kept, and, when connected, no entities left in Home Assistant. The files that remain, if any. */
    suspend fun eraseStored(): List<String> {
        _settings.value = MqttShellSettings()
        link.abandonConnect()
        applyLock.withLock {
            stopPolling()
            link.stop(remove = true)
            running = ""
            _settings.value = MqttShellSettings()
            secret = MqttSecret()
            _passwordLost.value = false
        }
        val left = mutableListOf<String>()
        if (!settingsStore.erase()) left += MqttSettingsStore.FILE_NAME
        secretLock.withLock {
            secret = MqttSecret()
            if (!secretStore.erase()) left += MqttCredentialStore.FILE_NAME
        }
        return left
    }

    private suspend fun wait(why: MqttWaiting) {
        _waiting.value = why
        if (link.status.value != MqttLinkStatus.Off) link.stop(remove = false)
        running = ""
    }

    /** Restart under the connected DE1's id once it differs from the link's, or once this device has a DE1 again; follow the role too. */
    private fun pollForId() {
        if (idPoll?.isActive == true) return
        idPoll = scope.launch(dispatcher) {
            while (isActive) {
                delay(idPollMs)
                val id = port.machineId()
                if ((id != null && (id != machineId || yielded)) || !port.holdsDe1()) apply()
            }
        }
    }

    private fun stopPolling() {
        idPoll?.cancel()
        idPoll = null
    }

    /**
     * A shot this device finished whose webhook fires: the `shot` topic, for
     * the DE1 it ran on. One the broker can't take now is never sent later
     * ([MqttLink.publishShot]).
     */
    fun noteShot(shot: MqttCompletedShot) {
        scope.launch(dispatcher) { if (port.holdsDe1() && bound()) link.publishShot(shot) }
    }

    /** The connected DE1 is the one the link runs for. */
    private fun bound(): Boolean = machineId != null && port.machineId() == machineId

    /**
     * Whether a command taken now may still be written: MQTT and commands
     * still on, the link still running with the settings as they are now, and
     * the same DE1. The link adds its own broker session to it.
     */
    private fun authority(): () -> Boolean {
        val config = running
        return {
            val s = _settings.value
            config.isNotEmpty() && running == config && s.enabled && s.publish.commands &&
                machineId?.let { configKey(s, it) } == config && port.holdsDe1() && bound()
        }
    }

    /**
     * The shot to publish: only one that finished since this start of the
     * link reached its broker. The link starts again for another broker or
     * DE1 and when MQTT is turned on, so a shot from before is never sent
     * (#1295's rule).
     */
    private fun shotToPublish(): MqttLastShot? {
        val since = link.reachedAtMs ?: return null
        return port.lastShot()?.takeIf { port.holdsDe1() && it.completedAtMs >= since }?.shot
    }

    private fun host() = object : MqttLinkHost {
        override fun inputs(nowMs: Long): MqttInputs = port.inputs(nowMs, bound(), shotToPublish())

        override fun machine(): MqttMachine {
            // The bound DE1's model and firmware, kept while it's away so the
            // device in Home Assistant doesn't change under it.
            if (!bound()) return machine ?: MqttMachine(cremaVersion = port.machine().cremaVersion)
            return port.machine().also { machine = it }
        }

        override fun menus() = port.menus()

        override fun hasDe1() = port.holdsDe1() && bound()

        override fun takenOver() {
            yielded = true
            scope.launch(dispatcher) { apply() }
        }

        override suspend fun run(command: MqttCommand, authorized: () -> Boolean): String? {
            // Never drive a DE1 other than the one these topics name.
            if (!port.holdsDe1()) return "This device doesn't control the DE1"
            if (!bound()) return "The DE1 isn't connected"
            val mine = authority()
            val allowed = { authorized() && mine() }
            return when (command) {
                MqttCommand.WakeIfAsleep -> power.run(wake = true, authorized = allowed)
                MqttCommand.SleepIfIdle -> power.run(wake = false, authorized = allowed)
                is MqttCommand.SelectProfile -> port.pickProfile(command.content.id, allowed)
                is MqttCommand.ArmRecipe -> port.armRecipe(command.content.id, allowed)
            }
        }

        override fun log(line: String) = port.log(line)
    }
}
