package coffee.crema.mqtt

import android.content.Context
import android.util.Log
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.eraseStore
import coffee.crema.persist.loadStore
import coffee.crema.security.DeviceSecretBox
import coffee.crema.security.SecretBox
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient
import kotlinx.serialization.json.Json
import java.io.File
import java.security.SecureRandom

/*
 * The broker password (#827, spec "Credentials › Android"): sealed by the
 * AndroidKeyStore key ([SecretBox]) in its own `mqtt.json`, beside
 * `decent.json`. Never in a backup (data_extraction_rules.xml excludes it,
 * and Crema's own backups carry only the non-secret settings), never logged,
 * never relayed, never handed to the core.
 */

@Serializable
data class MqttSecret(
    /** The broker password; null when none is kept. */
    val password: String? = null,
    /** The broker it was confirmed for: it is sent to no other. */
    val broker: MqttBroker? = null,
    /**
     * A password Crema made and showed, not confirmed for a broker yet: kept
     * so it's still the one the user pasted after Crema restarts. Never sent.
     */
    val pending: String? = null,
    /**
     * The kept password was lost (the key is gone: a reinstall, an
     * invalidated key): "Sign in again", and MQTT stays off.
     */
    val lost: Boolean = false,
    /**
     * The stored (sealed) password when the keystore couldn't open it this
     * start ([SecretBox.Opened.Unavailable]); in memory only. [password] is
     * null meanwhile, and a save writes this back unchanged, so a keystore
     * not ready at boot never erases it.
     */
    @Transient val unopened: String? = null,
) {
    /** The password for [broker], or null when none was confirmed for it. */
    fun passwordFor(broker: MqttBroker): String? = password.takeIf { this.broker == broker }

    /**
     * The password if the user, setting up [broker], may keep it: it stays
     * with its host (the core's rule), and Connect then confirms it there.
     */
    fun carriedTo(broker: MqttBroker): String? = password?.takeIf { this.broker != null && MqttCore.carry(this.broker, broker).password }

    /** Never the password. */
    override fun toString(): String = "MqttSecret(kept=${password != null}, pending=${pending != null}, lost=$lost, unopened=${unopened != null})"
}

/** Persistence for [MqttSecret]: an interface so the controller is testable in memory. */
interface MqttSecretStore {
    suspend fun load(): MqttSecret

    /** Write [secret]; false (logged, without it) when it could not be stored. */
    suspend fun save(secret: MqttSecret): Boolean

    /** Delete it (Erase all data, turning MQTT off). True when nothing remains. */
    suspend fun erase(): Boolean
}

/**
 * The at-rest form: the password sealed (or the unopened one kept). Always
 * sealed, whatever it looks like: [password] is plaintext in memory, and the
 * user's own may start with [SecretBox.PREFIX].
 */
internal fun MqttSecret.sealedWith(box: SecretBox): MqttSecret =
    copy(password = password?.let(box::wrap) ?: unopened, pending = pending?.let(box::wrap))

/** The in-memory form, and whether to save it again (a plaintext or lost one). */
internal fun MqttSecret.openedWith(box: SecretBox): Pair<MqttSecret, Boolean> {
    // One that doesn't open is made again; it was never in use.
    val made = (box.openOrNull(pending) as? SecretBox.Opened.Value)?.value
    return copy(pending = made).openedPassword(box)
}

private fun MqttSecret.openedPassword(box: SecretBox): Pair<MqttSecret, Boolean> {
    val stored = password ?: return this to false
    return when (val o = box.open(stored)) {
        is SecretBox.Opened.Value -> copy(password = o.value) to o.migrate
        SecretBox.Opened.Lost -> MqttSecret(pending = pending, lost = true) to true
        SecretBox.Opened.Unavailable -> copy(password = null, unopened = stored) to false
    }
}

class MqttCredentialStore(
    private val context: Context,
    private val json: Json,
    private val box: SecretBox = DeviceSecretBox.instance,
) : MqttSecretStore {
    private val file get() = File(context.filesDir, FILE_NAME)

    override suspend fun load(): MqttSecret = withContext(Dispatchers.IO) {
        val raw = when (val outcome = loadStore(file, "MQTT sign-in") { json.decodeFromString(MqttSecret.serializer(), it) }) {
            is SafeLoad.Loaded -> outcome.value
            SafeLoad.Absent, is SafeLoad.Corrupt, is SafeLoad.Unavailable -> return@withContext MqttSecret()
        }
        SafeFile.purgeCopies(file)
        val (secret, resave) = raw.openedWith(box)
        if (resave) write(secret)
        secret
    }

    override suspend fun save(secret: MqttSecret): Boolean = withContext(Dispatchers.IO) { write(secret) }

    override suspend fun erase(): Boolean = withContext(Dispatchers.IO) { eraseStore(file) }

    private fun write(secret: MqttSecret): Boolean = try {
        // No `.bak` copies of a sealed password.
        SafeFile.writeCredential(file, json.encodeToString(MqttSecret.serializer(), secret.sealedWith(box)), "MQTT sign-in")
        true
    } catch (e: Exception) {
        // A keystore failure while sealing included: never fall back to plaintext.
        Log.e(TAG, "couldn't save $FILE_NAME (${e.javaClass.simpleName})")
        false
    }

    internal companion object {
        const val FILE_NAME = "mqtt.json"
        const val TAG = "MqttCredentialStore"
    }
}

/**
 * A new broker password from [random] (the platform's `SecureRandom`), in
 * the core's format (`xxxx-xxxx-xxxx-xxxx-xxxx`, 100 bits).
 */
fun generateBrokerPassword(random: SecureRandom = SecureRandom()): String {
    val bytes = ByteArray(mqttLink.passwordBytes.toInt()).also(random::nextBytes)
    return coffee.crema.core.formatBrokerPassword(bytes)
}
