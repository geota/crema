package coffee.crema.mqtt

import coffee.crema.core.MqttCommand
import coffee.crema.core.MqttInputs
import coffee.crema.core.MqttMachine
import coffee.crema.core.MqttPinnedProfile
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** What the session tells MQTT (the app's [MqttSessionPort] reads the VM). */
interface MqttSessionPort {
    /** Whether this device holds the DE1: not a remote of a hub, not a replay. */
    fun holdsDe1(): Boolean

    /** The connected DE1's id for the topics, or null until it said which (or none is connected). */
    fun machineId(): String?

    /** The machine and Crema now; [bound] false reads the DE1 as disconnected. */
    fun inputs(nowMs: Long, bound: Boolean): MqttInputs

    fun pinned(): List<MqttPinnedProfile>

    /** The connected DE1's model and firmware, and Crema's version. */
    fun machine(): MqttMachine

    /** Pick profile [id] as a remote's pick would, behind its gates: null when picked, or why not. */
    suspend fun pickProfile(id: String): String?

    /** A line for the event log. Never a username or password. */
    fun log(line: String)
}

/** Why the link isn't running although MQTT is on. */
enum class MqttWaiting { Address, Password, De1, Remote }

/**
 * This device's MQTT (#827): it reads the settings and the password, works
 * out the DE1's id, and starts or stops the [MqttLink]. It lives in the
 * Application-owned session, so it also publishes during a headless window.
 *
 * Authority (as on web, #828): a command may be written only while MQTT is
 * on, commands are on, the link's config and broker session are the ones it
 * came on, and the connected DE1 is the one the topics name. The power
 * write checks it once more at its turn on the GATT lane ([MqttPower]).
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
    private val idPollMs: Long = ID_POLL_MS,
) {
    private val _settings = MutableStateFlow(MqttShellSettings())
    val settings: StateFlow<MqttShellSettings> = _settings.asStateFlow()

    private val _waiting = MutableStateFlow<MqttWaiting?>(null)
    val waiting: StateFlow<MqttWaiting?> = _waiting.asStateFlow()

    /** The kept password was lost (the key is gone): "Sign in again". */
    private val _passwordLost = MutableStateFlow(false)
    val passwordLost: StateFlow<Boolean> = _passwordLost.asStateFlow()

    private var secret = MqttSecret()
    private var loaded = false

    /** The id the link runs with: the DE1 it was started for. */
    @Volatile private var machineId: String? = null
    private var machine: MqttMachine? = null

    /** The config the link runs with, without the password, to restart only on a change. */
    @Volatile private var running: String = ""
    private val applyLock = Mutex()
    private var idPoll: Job? = null

    val link = MqttLink(scope, dispatcher, connector, host(), core, now)

    /** Load the settings and the password, then start if MQTT is on. */
    fun start() {
        scope.launch(dispatcher) {
            applyLock.withLock {
                _settings.value = settingsStore.load()
                secret = secretStore.load()
                _passwordLost.value = secret.lost
                loaded = true
            }
            apply()
        }
    }

    /** Change the settings (the page's rows), save them, and apply. [remove]: on turning off, take the entities out of Home Assistant. */
    fun update(remove: Boolean = false, change: (MqttShellSettings) -> MqttShellSettings) {
        scope.launch(dispatcher) {
            val next = applyLock.withLock {
                change(_settings.value).checked().also {
                    _settings.value = it
                    settingsStore.save(it)
                }
            }
            apply(remove = remove && !next.enabled)
        }
    }

    /** Keep [password] for the broker (sealed), then apply. False when it couldn't be stored. */
    suspend fun keepPassword(password: String): Boolean {
        val next = MqttSecret(password = password)
        val saved = secretStore.save(next)
        applyLock.withLock {
            if (saved) {
                secret = next
                _passwordLost.value = false
            }
        }
        apply()
        return saved
    }

    /** Bring the link in line with the settings, the password and the DE1. */
    suspend fun apply(remove: Boolean = false) = applyLock.withLock {
        if (!loaded) return@withLock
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
        val password = if (s.signIn == MqttSignIn.None) null else secret.password
        if (s.signIn != MqttSignIn.None && password == null) return@withLock wait(MqttWaiting.Password)
        // The connected DE1's id; with none connected, the last one's, for
        // its availability only ([bound] keeps its commands and numbers out).
        val id = port.machineId() ?: machineId
        pollForId()
        if (id == null) return@withLock wait(MqttWaiting.De1)
        if (id != machineId) machine = null
        machineId = id
        _waiting.value = null
        val key = listOf(s.host, s.port, s.tls, s.trustedFingerprint, s.signIn, s.signInUsername, s.publish, id).toString()
        if (key == running && link.status.value != MqttLinkStatus.Off) return@withLock
        running = key
        link.start(
            MqttLinkConfig(
                host = s.host,
                port = s.port,
                tls = if (s.tls) MqttTls(s.trustedFingerprint) else null,
                username = s.signInUsername,
                password = password,
                settings = s.publish,
                machineId = id,
            ),
        )
    }

    /** Stop for good (the session ends): Crema reads offline at once. */
    suspend fun stop() {
        applyLock.withLock {
            stopPolling()
            link.stop(remove = false)
            running = ""
        }
    }

    /** Erase all data: off, and nothing kept. The files that remain, if any. */
    suspend fun eraseStored(): List<String> {
        applyLock.withLock {
            stopPolling()
            link.stop(remove = false)
            running = ""
            _settings.value = MqttShellSettings()
            secret = MqttSecret()
            _passwordLost.value = false
        }
        val left = mutableListOf<String>()
        if (!settingsStore.erase()) left += MqttSettingsStore.FILE_NAME
        if (!secretStore.erase()) left += MqttCredentialStore.FILE_NAME
        return left
    }

    private suspend fun wait(why: MqttWaiting) {
        _waiting.value = why
        if (link.status.value != MqttLinkStatus.Off) link.stop(remove = false)
        running = ""
    }

    /** Restart under the connected DE1's id once it differs from the link's; follow the role too. */
    private fun pollForId() {
        if (idPoll?.isActive == true) return
        idPoll = scope.launch(dispatcher) {
            while (isActive) {
                delay(idPollMs)
                val id = port.machineId()
                if ((id != null && id != machineId) || !port.holdsDe1()) apply()
            }
        }
    }

    private fun stopPolling() {
        idPoll?.cancel()
        idPoll = null
    }

    /** The connected DE1 is the one the link runs for. */
    private fun bound(): Boolean = machineId != null && port.machineId() == machineId

    /**
     * Whether a command taken now may still be written: MQTT and commands
     * still on, the same link config, and the same DE1. The link adds its
     * own broker session to it.
     */
    private fun authority(): () -> Boolean {
        val config = running
        return {
            running == config && config.isNotEmpty() && _settings.value.enabled &&
                _settings.value.publish.commands && port.holdsDe1() && bound()
        }
    }

    private fun host() = object : MqttLinkHost {
        override fun inputs(nowMs: Long): MqttInputs = port.inputs(nowMs, bound())

        override fun pinned(): List<MqttPinnedProfile> = port.pinned()

        override fun machine(): MqttMachine {
            // The bound DE1's model and firmware, kept while it's away so the
            // device in Home Assistant doesn't change under it.
            if (!bound()) return machine ?: MqttMachine(cremaVersion = port.machine().cremaVersion)
            return port.machine().also { machine = it }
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
                is MqttCommand.SelectProfile -> if (allowed()) port.pickProfile(command.content.id) else MqttPower.COMMANDS_OFF
            }
        }

        override fun log(line: String) = port.log(line)
    }

    companion object {
        /** How often to check which DE1 is connected. */
        const val ID_POLL_MS = 3000L
    }
}
