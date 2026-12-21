package coffee.crema.mqtt

import android.content.Context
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
    /** TLS, trusting the system CAs or [trustedFingerprint]. */
    val tls: Boolean = false,
    /** The SHA-256 fingerprint of a self-signed certificate the user trusted (`AA:BB:…`). */
    val trustedFingerprint: String? = null,
    val signIn: MqttSignIn = MqttSignIn.Generated,
    /** The username for an own sign-in; [GENERATED_USERNAME] for a generated one. */
    val username: String = "",
    /** What the core publishes and whether commands run (B5: off). */
    val publish: MqttSettings = DEFAULT_PUBLISH,
) {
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
        trustedFingerprint = trustedFingerprint?.takeIf { it.length <= MAX_FINGERPRINT },
        username = username.takeIf { it.length <= MAX_USERNAME } ?: d.username,
        publish = publish.takeIf { core.check(it) == null } ?: d.publish,
    )
}

private const val MAX_HOST = 253
private const val MAX_USERNAME = 256
private const val MAX_FINGERPRINT = 128

interface MqttShellSettingsStore {
    suspend fun load(): MqttShellSettings

    suspend fun save(settings: MqttShellSettings): Boolean

    suspend fun erase(): Boolean
}

class MqttSettingsStore(private val context: Context, private val json: Json) : MqttShellSettingsStore {
    private val file get() = File(context.filesDir, FILE_NAME)

    override suspend fun load(): MqttShellSettings = withContext(Dispatchers.IO) {
        when (val outcome = loadStore(file, WHAT) { json.decodeFromString(MqttShellSettings.serializer(), it) }) {
            is SafeLoad.Loaded -> outcome.value.checked()
            SafeLoad.Absent, is SafeLoad.Corrupt, is SafeLoad.Unavailable -> MqttShellSettings()
        }
    }

    override suspend fun save(settings: MqttShellSettings): Boolean = withContext(Dispatchers.IO) {
        saveStore(file, WHAT) { json.encodeToString(MqttShellSettings.serializer(), settings) }
    }

    override suspend fun erase(): Boolean = withContext(Dispatchers.IO) { eraseStore(file) }

    internal companion object {
        const val FILE_NAME = "mqtt-settings.json"
        const val WHAT = "MQTT settings"
    }
}
