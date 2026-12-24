package coffee.crema.mqtt

import coffee.crema.core.MqttSettings
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject

/*
 * The MQTT settings in a backup (#1296): this shell's own `mqtt` object in
 * the settings line. Never the password ([MqttCredentialStore] has it), and
 * nothing that is a decision made on this device: whether MQTT is on, the
 * certificate the user trusted, and whether the search found the broker.
 */

/** What a backup carries of [MqttShellSettings], by name: a new field stays out until it is listed. */
private val BACKUP_KEYS = listOf("host", "port", "tls", "signIn", "username", "publish")

/** These settings for a backup, or null when MQTT was never set up here. */
internal fun MqttShellSettings.forBackup(json: Json): JsonObject? {
    // A host the setup would refuse can hold a sign-in ("user:pw@host"): left out.
    val shared = copy(host = host.takeIf { mqttHostProblem(it) == null }.orEmpty()).backupFields(json)
    return shared.takeIf { it != MqttShellSettings().backupFields(json) }
}

/** Every field written, defaults too: a later default never changes what a backup said. */
private fun MqttShellSettings.backupFields(json: Json): JsonObject =
    JsonObject(Json(json) { encodeDefaults = true }.encodeToJsonElement(MqttShellSettings.serializer(), this).jsonObject.filterKeys { it in BACKUP_KEYS })

/** A backup's `mqtt` object, checked as on load; a field that can't be read is its default. */
internal fun mqttSettingsFromBackup(backup: JsonObject, json: Json): MqttShellSettings {
    val d = MqttShellSettings()
    val publish = readFields(json, MqttSettings.serializer(), d.publish, backup["publish"] as? JsonObject)
    val top = readFields(json, MqttShellSettings.serializer(), d, JsonObject(backup.filterKeys { it in BACKUP_KEYS && it != "publish" }))
    return top.copy(host = top.host.takeIf { mqttHostProblem(it) == null }.orEmpty(), publish = publish).checked()
}

/** [defaults] with each of [fields] it can read, one at a time. */
private fun <T> readFields(json: Json, serializer: KSerializer<T>, defaults: T, fields: JsonObject?): T {
    val base = json.encodeToJsonElement(serializer, defaults).jsonObject
    fun read(over: Map<String, JsonElement>): T? = runCatching { json.decodeFromJsonElement(serializer, JsonObject(base + over)) }.getOrNull()
    return read(fields.orEmpty().filter { read(mapOf(it.key to it.value)) != null }) ?: defaults
}

/**
 * These settings, from a backup, over [now]: MQTT off, and commands on only
 * if they are on here already, so a restore turns neither on. The caller's
 * [following] then turns them off for another broker.
 */
internal fun MqttShellSettings.restoredOver(now: MqttShellSettings): MqttShellSettings = copy(
    enabled = false,
    // This device's own: it counts only for the broker it was trusted for.
    trusted = now.trusted,
    foundHere = now.foundHere && now.broker.host == broker.host,
    publish = publish.copy(commands = publish.commands && now.publish.commands),
)
