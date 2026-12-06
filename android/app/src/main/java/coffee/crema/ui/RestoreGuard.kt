package coffee.crema.ui

import coffee.crema.core.CommonSettings
import coffee.crema.core.GuardedVisualizerPrefs
import coffee.crema.core.HeldWebhook
import coffee.crema.core.VisualizerSyncPrefs
import coffee.crema.core.webhookRestoreHoldJson
import coffee.crema.settings.AppPrefs
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import coffee.crema.core.guardRestoredVisualizerPrefs as coreGuardRestoredVisualizerPrefs

/*
 * Restoring a backup never widens what Crema shares (review 05 P3-1). A backup
 * can come from someone else, so a Visualizer `privacy` that is more public,
 * `includeNotes` / `includeProfile` / `autoUpload` turning on, or a sync
 * direction that starts pushing, are NOT applied: this device keeps its
 * current value and the restore notice says so. The rule
 * lives in the core (`de1_domain::guard_restored_visualizer_prefs`, shared with
 * the web shell, which asks for confirmation instead).
 *
 * A backup's webhook settings (#661) are held too: this device keeps its own
 * and the user is asked, with the host the URL sends to
 * (`de1_domain::webhook_restore_hold`, shared with the web shell). Declining
 * keeps this device's values.
 */

/** [incoming] guarded against [current]; on a bridge failure, keep [current] entirely. */
internal fun guardRestoredPrefs(
    current: VisualizerSyncPrefs,
    incoming: VisualizerSyncPrefs,
    json: Json,
): GuardedVisualizerPrefs = runCatching {
    json.decodeFromString(
        GuardedVisualizerPrefs.serializer(),
        coreGuardRestoredVisualizerPrefs(
            json.encodeToString(VisualizerSyncPrefs.serializer(), current),
            json.encodeToString(VisualizerSyncPrefs.serializer(), incoming),
        ),
    )
}.getOrElse { GuardedVisualizerPrefs(apply = current, held = GUARDED_SHARING_FIELDS) }

/** Every field the core guard can hold, in its order: the fail-closed report. */
internal val GUARDED_SHARING_FIELDS = listOf(
    "privacy", "includeNotes", "autoUpload", "includeProfile",
    "shotsDirection", "beansDirection", "roastersDirection",
)

/** The restore-notice suffix for the fields a restore kept, or null when none were held. */
internal fun heldSharingNotice(held: List<String>): String? {
    val names = held.mapNotNull {
        when (it) {
            "privacy" -> "upload privacy"
            "includeNotes" -> "tasting notes in uploads"
            "autoUpload" -> "auto-upload"
            "includeProfile" -> "profile in uploads"
            "shotsDirection" -> "shot sync direction"
            "beansDirection" -> "bean sync direction"
            "roastersDirection" -> "roaster sync direction"
            else -> null
        }
    }.distinct()
    if (names.isEmpty()) return null
    val list = if (names.size == 1) names[0] else names.dropLast(1).joinToString(", ") + " and " + names.last()
    return "Kept this device's Visualizer $list; change them in Settings › Sharing if you want the backup's."
}

/**
 * The backup's webhook block to ask about, by the core's rule: [incoming] is the
 * backup's `common` block as written (before sanitize, so a field it lacks reads
 * as this device's). Null when nothing would be sent anywhere new, when the
 * backup's URL is one Crema won't send to, or on a bridge failure (nothing is
 * offered, and this device's values stay).
 */
internal fun heldWebhook(current: CommonSettings, incoming: JsonObject?, json: Json): HeldWebhook? {
    if (incoming == null) return null
    return runCatching {
        val input = buildJsonObject {
            put("current", json.encodeToJsonElement(CommonSettings.serializer(), current))
            put("incoming", incoming)
        }
        json.decodeFromString(HeldWebhook.serializer().nullable, webhookRestoreHoldJson(input.toString()))
    }.getOrNull()
}

/** These prefs with [from]'s webhook settings: a restore applies the backup's only on the user's OK. */
internal fun AppPrefs.keepingWebhook(from: AppPrefs): AppPrefs =
    copy(webhookEnabled = from.webhookEnabled, webhookUrl = from.webhookUrl, webhookEvents = from.webhookEvents)

/**
 * The confirm dialog's body for [held] over this device's [current] settings:
 * only what would change. A new address shows its parsed host on its own
 * line, then the full address; changed events are named.
 */
internal fun heldWebhookMessage(held: HeldWebhook, current: WebhookSettingsUi): String {
    val lines = mutableListOf<String>()
    val address = "\n    ${held.host}\n    Full address: ${held.url}"
    // The held URL is normalized: compare it with this device's, normalized (blank if refused).
    val currentUrl = coffee.crema.net.webhookUrlVerdict(current.url, Json).normalized.orEmpty()
    val newUrl = held.url != currentUrl
    when {
        newUrl && held.host == null -> {
            lines += "• Clear the webhook URL"
            if (held.enabled != current.enabled) lines += if (held.enabled) "• Turn webhooks on" else "• Turn webhooks off"
        }
        newUrl && held.enabled -> lines += "• Send events to a webhook at:$address"
        newUrl -> lines += "• Set the webhook address to ${held.host} (left switched off)\n    Full address: ${held.url}"
        held.enabled && !current.enabled -> lines += "• Turn webhooks on, sending to:$address"
        !held.enabled && current.enabled -> lines += "• Turn webhooks off"
    }
    if (held.events != current.events) {
        val on = WEBHOOK_EVENT_TITLES.filter { held.events.on(it.first) }.map { it.second }
        lines += if (on.isEmpty()) "• Send no events" else "• Send these events: ${on.joinToString(", ")}"
    }
    return "The backup also wants to:\n${lines.joinToString("\n")}\n\nOnly apply this if the backup is yours. Your data was restored either way."
}
