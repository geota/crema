package coffee.crema.mqtt

enum class MqttTone { Ok, Idle, Bad }

/** The Home automation page's hero (#827): one title, one line under it. */
data class MqttStatusLine(val title: String, val detail: String?, val tone: MqttTone)

/** The broker as shown: its host, and `· TLS`. */
fun MqttShellSettings.brokerLabel(): String = if (tls) "${host.trim()} · TLS" else host.trim()

/**
 * The hero for the link as it is. [clock] writes a time of day, [passwordLost]
 * is a sealed password whose key is gone.
 */
fun mqttStatusLine(
    settings: MqttShellSettings,
    status: MqttLinkStatus,
    waiting: MqttWaiting?,
    lastCommand: MqttLastCommand?,
    passwordLost: Boolean,
    nowMs: Long,
    clock: (Long) -> String,
): MqttStatusLine {
    val at = "${settings.host.trim()}:${settings.port}"
    if (!settings.enabled) return MqttStatusLine("Not connected", settings.host.trim().takeIf { it.isNotEmpty() }, MqttTone.Idle)
    when (waiting) {
        MqttWaiting.Address -> return MqttStatusLine("Not connected", "Set up your broker first.", MqttTone.Bad)
        MqttWaiting.Password -> return MqttStatusLine(
            "Sign in again",
            if (passwordLost) "This device can no longer open the password it kept." else "There is no password for this broker yet.",
            MqttTone.Bad,
        )
        MqttWaiting.De1 -> return MqttStatusLine("Waiting for the DE1", "Crema connects to the broker once the DE1 is connected.", MqttTone.Idle)
        MqttWaiting.TakenOver -> return MqttStatusLine(mqttLink.anotherPublishes, mqttLink.anotherPublishesHint, MqttTone.Idle)
        MqttWaiting.Remote -> return MqttStatusLine("Not connected", "The device that holds the DE1 publishes it.", MqttTone.Idle)
        null -> Unit
    }
    return when (status) {
        MqttLinkStatus.Off, MqttLinkStatus.Connecting -> MqttStatusLine("Connecting to ${settings.brokerLabel()}…", null, MqttTone.Idle)
        is MqttLinkStatus.Connected -> MqttStatusLine(
            "Connected to ${settings.brokerLabel()}",
            listOfNotNull(
                if (settings.publish.discovery) "${status.entities} entities in Home Assistant" else "plain topics, no discovery",
                lastCommand?.let { "last command ${clock(it.atMs)} ${it.text}" },
            ).joinToString(" · "),
            MqttTone.Ok,
        )
        is MqttLinkStatus.Retrying -> {
            val inS = ((status.atMs - nowMs + 999) / 1000).coerceAtLeast(0)
            when (status.reason) {
                MqttRetryReason.WrongPassword ->
                    MqttStatusLine("Wrong username or password: check it was pasted into the broker", "Trying again in $inS s.", MqttTone.Bad)
                MqttRetryReason.Unreachable -> MqttStatusLine("Can’t reach $at · retrying in $inS s", null, MqttTone.Bad)
            }
        }
        is MqttLinkStatus.Untrusted -> MqttStatusLine(
            if (status.changed) "Certificate changed since you trusted it" else "The broker’s certificate isn’t trusted yet",
            "Nothing was sent. Compare its fingerprint before you trust it.",
            MqttTone.Bad,
        )
    }
}
