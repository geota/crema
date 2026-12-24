package coffee.crema.mqtt

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** The three steps of the setup sheet (spec, "User flows"). */
enum class MqttSetupStep { Find, SignIn, Connect }

/** What the setup sheet shows: a draft, in force only once Connect is tapped. */
data class MqttSetupState(
    val step: MqttSetupStep = MqttSetupStep.Find,
    val found: List<MqttFoundBroker> = emptyList(),
    /** The search has run a while and found nothing. */
    val nothingFound: Boolean = false,
    /** "Enter an address instead". */
    val manual: Boolean = false,
    /** The listed broker picked. */
    val picked: MqttFoundBroker? = null,
    val host: String = "",
    val port: String = MqttShellSettings.DEFAULT_PORT.toString(),
    val tls: Boolean = false,
    val signIn: MqttSignIn = MqttSignIn.Generated,
    val username: String = "",
    /** The password Crema made, as shown; null until it is made. */
    val made: String? = null,
    /** An own password as typed; null or empty keeps the one this broker has. */
    val typed: String? = null,
    /** This broker already has an own password, so the field may stay empty. */
    val hasKept: Boolean = false,
    /** Connect turned commands off: they were allowed for another broker. */
    val commandsWentOff: Boolean = false,
    /** Why the step can't go on. */
    val problem: String? = null,
    val busy: Boolean = false,
) {
    /** The broker the draft names. */
    val broker: MqttBroker get() = MqttShellSettings(host = host, port = port.toIntOrNull() ?: 0, tls = tls).broker

    val addressProblem: String?
        get() = withPortFromHost().let { mqttHostProblem(it.host.trim()) ?: if (it.port.toIntOrNull() in 1..65535) null else "The port is a number from 1 to 65535." }

    /** A "host:port" in the host field fills both, once the user moves on: not while it's typed. */
    internal fun withPortFromHost(): MqttSetupState {
        val at = host.trim().split(':')
        // More colons are an IPv6 address.
        if (at.size != 2) return this
        return copy(host = at[0], port = at[1], tls = tls || at[1].toIntOrNull() == MqttShellSettings.DEFAULT_TLS_PORT)
    }

    val canNext: Boolean get() = (manual || picked != null) && addressProblem == null

    /** Never a password. */
    override fun toString(): String = "MqttSetupState($step, $host:$port, tls=$tls, $signIn)"
}

/** Why [host] can't be a broker's host name or address, or null. */
fun mqttHostProblem(host: String): String? = when {
    host.isEmpty() -> "Enter the broker’s host name or address."
    "://" in host || '/' in host -> "Only the host name or address, like homeassistant.local or 192.168.1.10."
    '@' in host -> "The username and password go in the next step."
    host.length > 253 || !host.all { it.isLetterOrDigit() || it in ".-_:%" } -> "That isn’t a host name or address."
    else -> null
}

/**
 * First-time setup and later changes of the broker (#827): find it, sign in,
 * connect. Everything here is a draft: the link in use, its password and the
 * settings stay as they are until [connect]. The search runs only while the
 * first step is open.
 */
class MqttSetup(
    private val scope: CoroutineScope,
    private val controller: MqttController,
    private val search: () -> Flow<List<MqttFoundBroker>>,
    private val makePassword: () -> String = { generateBrokerPassword() },
) {
    private val _state = MutableStateFlow<MqttSetupState?>(null)

    /** The open sheet, or null. */
    val state: StateFlow<MqttSetupState?> = _state.asStateFlow()
    private var searching: Job? = null

    /**
     * Counts the drafts: any change, step or closing is another one, so what
     * was sent for an earlier draft (Connect) no longer moves the sheet. That
     * Connect itself still counts; the page shows the settings it made.
     */
    private var draft = 0

    /** Open the sheet at [step] with the settings as they are; [tls] asks for another encryption, and its usual port. */
    fun open(step: MqttSetupStep = MqttSetupStep.Find, tls: Boolean? = null) {
        val s = controller.settings.value
        val changed = tls != null && tls != s.tls
        draft++
        _state.value = MqttSetupState(
            step = step,
            manual = s.host.isNotEmpty(),
            host = s.host,
            port = (if (changed) swappedPort(s.port, tls == true) else s.port).toString(),
            tls = tls ?: s.tls,
            signIn = s.signIn,
            username = s.username,
        )
        enter(step)
    }

    fun close() {
        draft++
        searching?.cancel()
        searching = null
        _state.value = null
    }

    fun pick(broker: MqttFoundBroker) {
        // Encrypted where it answers there.
        val tls = MqttShellSettings.DEFAULT_TLS_PORT in broker.ports
        address {
            it.copy(
                picked = broker, manual = false, host = broker.host, tls = tls,
                port = (if (tls) MqttShellSettings.DEFAULT_TLS_PORT else broker.ports.first()).toString(),
            )
        }
    }

    fun enterAddress() = edit { it.copy(manual = true, picked = null) }

    fun setHost(text: String) = address { it.copy(host = text) }

    fun setPort(text: String) = address { it.copy(port = text.filter(Char::isDigit).take(5)) }

    fun setTls(on: Boolean) = address { it.copy(tls = on, port = it.port.toIntOrNull()?.let { p -> swappedPort(p, on).toString() } ?: it.port) }

    fun setSignIn(signIn: MqttSignIn) {
        edit { it.copy(signIn = signIn, made = null, hasKept = false) }
        readPassword()
    }

    fun setUsername(text: String) = edit { it.copy(username = text) }

    fun setTyped(text: String) = edit { it.copy(typed = text) }

    /** "Make a new password": shown now, used once Connect is tapped. */
    fun newPassword() {
        scope.launch {
            val made = controller.madePassword(fresh = true, makePassword)
            edit { it.copy(made = made) }
        }
    }

    fun next() {
        val s = _state.value ?: return
        if (s.step != MqttSetupStep.Find || !s.canNext) return
        address { it.withPortFromHost() }
        enter(MqttSetupStep.SignIn)
    }

    fun back() {
        val to = when (_state.value?.step) {
            MqttSetupStep.Connect -> MqttSetupStep.SignIn
            MqttSetupStep.SignIn -> MqttSetupStep.Find
            else -> return
        }
        enter(to)
    }

    /** Confirm the broker and the sign-in shown, and connect. Only now does a password belong to this broker. */
    fun connect() {
        val s = _state.value ?: return
        if (s.busy) return
        s.addressProblem?.let { why -> return edit { it.copy(problem = why) } }
        edit { it.copy(busy = true) }
        val sent = draft
        scope.launch {
            val password = when (s.signIn) {
                MqttSignIn.Generated -> s.made?.let(MqttPasswordChoice::Made)
                MqttSignIn.Own -> s.typed?.takeIf { it.isNotEmpty() }?.let(MqttPasswordChoice::Typed) ?: MqttPasswordChoice.Kept
                MqttSignIn.None -> MqttPasswordChoice.None
            }
            val noPassword = if (s.signIn == MqttSignIn.Own) "Enter the password." else "Make a new password for this broker."
            val result = when {
                s.signIn == MqttSignIn.Own && s.username.isBlank() -> null
                password == null -> MqttConnectResult.NoPassword
                else -> controller.connect(password) {
                    it.copy(
                        host = s.host.trim(), port = s.port.toInt(), tls = s.tls,
                        foundHere = s.picked != null || (it.foundHere && it.host == s.host.trim()), signIn = s.signIn,
                        username = if (s.signIn == MqttSignIn.Own) s.username.trim() else it.username,
                    )
                }
            }
            if (sent != draft) return@launch
            val problem = when (result) {
                is MqttConnectResult.Connecting -> {
                    edit { it.copy(typed = null, commandsWentOff = result.commandsWentOff) }
                    return@launch enter(MqttSetupStep.Connect)
                }
                MqttConnectResult.NoPassword -> noPassword
                MqttConnectResult.NotStored -> "This device couldn’t store the password safely, so nothing was changed. Try again."
                null -> "Enter the username."
            }
            _state.update { it?.copy(busy = false, problem = problem) }
        }
    }

    /** The password this broker already has, or the one Crema makes for it, for the sign-in step. */
    private fun readPassword() {
        val s = _state.value ?: return
        scope.launch {
            val kept = if (s.signIn == MqttSignIn.None) null else controller.keptPassword(s.signIn, s.broker)
            val made = if (s.signIn == MqttSignIn.Generated) kept ?: controller.madePassword(fresh = false, makePassword) else null
            _state.update {
                // Read for a draft that has moved on: not this one's.
                if (it == null || it.broker != s.broker || it.signIn != s.signIn) it
                else it.copy(made = it.made ?: made, hasKept = kept != null && s.signIn == MqttSignIn.Own)
            }
        }
    }

    /** Go to [step]: the one way the sheet moves, so the search runs on the first step only. */
    private fun enter(step: MqttSetupStep) {
        edit { it.copy(step = step) }
        searching?.cancel()
        searching = null
        if (step == MqttSetupStep.SignIn) readPassword()
        if (step != MqttSetupStep.Find) return
        searching = scope.launch {
            launch {
                delay(NOTHING_AFTER_MS)
                _state.update { if (it != null && it.found.isEmpty()) it.copy(nothingFound = true) else it }
            }
            search().collect { list -> _state.update { it?.copy(found = list, nothingFound = it.nothingFound && list.isEmpty()) } }
        }
    }

    /** Change where the broker is: a password shown or typed for one broker isn't another's. */
    private fun address(change: (MqttSetupState) -> MqttSetupState) = edit {
        val next = change(it)
        if (next.broker == it.broker) next else next.copy(made = null, typed = null, hasKept = false)
    }

    /** Change the draft; one being connected is no longer this one. */
    private fun edit(change: (MqttSetupState) -> MqttSetupState) {
        draft++
        _state.update { it?.copy(busy = false, problem = null)?.let(change) }
    }

    private companion object {
        /** The spec's 5 s before "Enter an address instead" becomes the main button. */
        const val NOTHING_AFTER_MS = 5_000L

        /** The usual port for [tls] when [port] is the usual one for the other; any other port stays. */
        fun swappedPort(port: Int, tls: Boolean): Int = when {
            tls && port == MqttShellSettings.DEFAULT_PORT -> MqttShellSettings.DEFAULT_TLS_PORT
            !tls && port == MqttShellSettings.DEFAULT_TLS_PORT -> MqttShellSettings.DEFAULT_PORT
            else -> port
        }
    }
}
