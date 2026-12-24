package coffee.crema.mqtt

import android.content.Context
import coffee.crema.core.MqttBrokerCarry
import coffee.crema.core.MqttSettings
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.eraseStore
import coffee.crema.persist.loadStore
import coffee.crema.persist.saveStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.File

/*
 * This device's MQTT settings (#827): whether it publishes, the broker, how
 * it signs in, and what it publishes. Device-local, like the web's
 * `crema.mqtt.v1`: a broker on this Wi-Fi is this device's own business.
 * Never relayed. The password is not here: [MqttCredentialStore] keeps it.
 */

/**
 * A broker a password was confirmed for (#1295's rule): it goes to no other
 * host or port, and never in the clear after a TLS sign-in.
 */
@Serializable
data class MqttBroker(val host: String, val port: Int, val tls: Boolean)

/** How this device signs in to the broker (B4). */
@Serializable
enum class MqttSignIn {
    /** "Crema makes a password", with the username [MqttShellSettings.GENERATED_USERNAME]. */
    @SerialName("generated") Generated,

    /** "I already have a username and password". */
    @SerialName("own") Own,

    /** "No sign-in": an anonymous broker on your own network. */
    @SerialName("none") None,
}

@Serializable
data class MqttShellSettings(
    /** Publish (the master switch). */
    val enabled: Boolean = false,
    /** The broker's host name or address. */
    val host: String = "",
    val port: Int = DEFAULT_PORT,
    /** The setup's search listed it, rather than the user typing its address. */
    val foundHere: Boolean = false,
    /** TLS, trusting the system CAs or the certificate in [trusted]. */
    val tls: Boolean = false,
    /** The certificate the user trusted by its fingerprint, and for which broker. */
    val trusted: MqttTrust? = null,
    val signIn: MqttSignIn = MqttSignIn.Generated,
    /** The username for an own sign-in; [GENERATED_USERNAME] for a generated one. */
    val username: String = "",
    /** What the core publishes and whether commands run (B5: off). */
    val publish: MqttSettings = DEFAULT_PUBLISH,
) {
    /** The broker these settings name. */
    val broker: MqttBroker get() = MqttBroker(host.trim().lowercase(java.util.Locale.ROOT), port, tls)

    /** The fingerprint the user trusted for this broker, or null: one trusted for another host or port doesn't count. */
    val trustedFingerprint: String? get() = trusted?.takeIf { tls && it.host == broker.host && it.port == port }?.fingerprint

    /** The username this sign-in sends, or null. */
    val signInUsername: String?
        get() = when (signIn) {
            MqttSignIn.Generated -> GENERATED_USERNAME
            MqttSignIn.Own -> username.takeIf { it.isNotEmpty() }
            MqttSignIn.None -> null
        }

    companion object {
        const val DEFAULT_PORT = 1883
        const val DEFAULT_TLS_PORT = 8883

        /** The username a password Crema makes goes with, on Android (the core's `USERNAME_ANDROID`). */
        const val GENERATED_USERNAME = "crema"

        /** The core's defaults (`MqttSettings::default`). */
        val DEFAULT_PUBLISH = MqttSettings(
            baseTopic = "crema",
            discovery = true,
            discoveryPrefix = "homeassistant",
            entityPrefix = "decent_de1_",
            live = false,
            commands = false,
            profilePicks = false,
            includeNames = true,
        )
    }
}

/**
 * Any stored value, checked: a host, username or topic out of bounds, or
 * settings the core refuses, read as the defaults.
 */
internal fun MqttShellSettings.checked(core: MqttCoreBridges = MqttCore): MqttShellSettings {
    val d = MqttShellSettings()
    return copy(
        host = host.takeIf { it.length <= MAX_HOST } ?: d.host,
        port = port.takeIf { it in 1..65535 } ?: d.port,
        trusted = trusted?.takeIf { it.host.length <= MAX_HOST && it.fingerprint.length <= MAX_FINGERPRINT },
        username = username.takeIf { it.length <= MAX_USERNAME } ?: d.username,
        // Picks aren't a choice: never taken from what was stored.
        publish = (publish.takeIf { core.check(it) == null } ?: d.publish).copy(profilePicks = d.publish.profilePicks),
    )
}

/** What moving from [was]'s broker and sign-in to these keeps (the core's rule). */
internal fun MqttShellSettings.carriedFrom(was: MqttShellSettings): MqttBrokerCarry =
    MqttCore.carry(was.broker.takeIf { it.host.isNotEmpty() }, broker, was.signIn != MqttSignIn.None, signIn != MqttSignIn.None)

/**
 * These settings after [was], checked: another broker, or no sign-in any
 * more, turns commands off. They were allowed for the one before (#827).
 */
internal fun MqttShellSettings.following(was: MqttShellSettings): MqttShellSettings {
    val next = checked()
    if (!next.publish.commands || (was.broker == next.broker && was.signIn == next.signIn) || next.carriedFrom(was).commands) return next
    return next.copy(publish = next.publish.copy(commands = false))
}

private const val MAX_HOST = 253
private const val MAX_USERNAME = 256
private const val MAX_FINGERPRINT = 128

interface MqttShellSettingsStore {
    suspend fun load(): MqttShellSettings

    suspend fun save(settings: MqttShellSettings): Boolean

    suspend fun erase(): Boolean
}

/**
 * What was turned off while its save failed (#1295's rule): the file may
 * still say on, so a load reads it as off until a save lands or the user
 * turns it on. For the process: a new session loads the file again.
 */
internal class MqttHeldOff {
    private var enabled = false
    private var commands = false

    /** [settings] was saved, or not ([saved]). */
    @Synchronized fun noteSave(settings: MqttShellSettings, saved: Boolean) {
        enabled = !saved && !settings.enabled
        commands = !saved && !settings.publish.commands
    }

    /** What a load may believe of [stored]. */
    @Synchronized fun over(stored: MqttShellSettings): MqttShellSettings = stored.copy(
        enabled = stored.enabled && !enabled,
        publish = stored.publish.copy(commands = stored.publish.commands && !commands),
    )
}

class MqttSettingsStore internal constructor(
    private val context: Context,
    private val json: Json,
    private val heldOff: MqttHeldOff,
) : MqttShellSettingsStore {
    constructor(context: Context, json: Json) : this(context, json, processHeldOff)

    private val file get() = File(context.filesDir, FILE_NAME)

    override suspend fun load(): MqttShellSettings = withContext(Dispatchers.IO) {
        when (val outcome = loadStore(file, WHAT) { json.decodeFromString(MqttShellSettings.serializer(), it) }) {
            is SafeLoad.Loaded -> heldOff.over(outcome.value.checked())
            SafeLoad.Absent, is SafeLoad.Corrupt, is SafeLoad.Unavailable -> MqttShellSettings()
        }
    }

    override suspend fun save(settings: MqttShellSettings): Boolean = withContext(Dispatchers.IO) {
        saveStore(file, WHAT) { json.encodeToString(MqttShellSettings.serializer(), settings) }
            .also { heldOff.noteSave(settings, it) }
    }

    override suspend fun erase(): Boolean = withContext(Dispatchers.IO) {
        eraseStore(file).also { heldOff.noteSave(MqttShellSettings(), it) }
    }

    internal companion object {
        const val FILE_NAME = "mqtt-settings.json"
        const val WHAT = "MQTT settings"
        private val processHeldOff = MqttHeldOff()
    }
}
