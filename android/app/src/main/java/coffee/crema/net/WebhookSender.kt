package coffee.crema.net

import coffee.crema.ui.WebhookSettingsUi
import coffee.crema.core.WebhookTargetInput
import coffee.crema.core.WebhookUrlVerdict
import coffee.crema.core.webhookTargetJson
import coffee.crema.core.webhookUrlVerdictJson
import io.ktor.client.HttpClient
import io.ktor.client.request.request
import io.ktor.client.request.setBody
import io.ktor.http.ContentType
import io.ktor.http.HttpMethod
import io.ktor.http.content.TextContent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/*
 * Outgoing webhooks (#661, X19). The rules are the core's: which URLs Crema
 * POSTs to (`webhook_url_verdict`) and whether an event goes out
 * (`webhook_target`: webhooks on, the event on, an allowed URL), checked at
 * every send. Only the device holding the DE1 sends: a remote's copy of the
 * hub's events and a replay send nothing. The body is
 * `{type, payload, timestamp}` (epoch ms), the shape web sends.
 *
 * No retry beyond the shared client's resend of a request that provably
 * never left; a failure is a log line, never shown (a test send says why).
 *
 * A webhook URL often carries a secret in its path or query (a Home
 * Assistant webhook id, a token), and logs leave the device in diagnostics
 * exports. So no log line or result line prints a URL past its origin
 * (`scheme://host[:port]`): exception messages, which often quote the URL,
 * go through [scrubUrls] first.
 */

internal class WebhookSender(
    private val scope: CoroutineScope,
    private val settings: () -> WebhookSettingsUi,
    /** This device holds the DE1 (not a remote, not a replay): only it sends. */
    private val sends: () -> Boolean,
    private val log: (String) -> Unit,
    private val json: Json,
    /** A plain-https client, but http is allowed: the core's rule (checked first) lets
     *  http through only to this device, for development. */
    private val http: HttpClient = HttpClients.create(TIMEOUT_MS, TIMEOUT_MS, httpsOnly = false),
    private val io: CoroutineDispatcher = Dispatchers.IO,
    private val now: () -> Long = System::currentTimeMillis,
) {
    /** Send [eventType] with [payload] if this device sends and the user has it on. Fire and forget. */
    fun fire(eventType: String, payload: JsonObject) {
        if (!sends()) return
        val url = target(settings(), eventType) ?: return
        val body = body(eventType, payload)
        val origin = urlOrigin(url)
        scope.launch(io) {
            try {
                val status = post(url, body)
                if (status !in 200..299) log("Webhook $eventType to $origin: the server answered $status")
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("Webhook $eventType to $origin failed: ${e.javaClass.simpleName}: ${scrubUrls(e.message, url)}")
            }
        }
    }

    /** "Send test": the result line Settings shows. */
    suspend fun sendTest(url: String): String {
        val verdict = verdict(url)
        val target = verdict.normalized ?: return "Failed: ${verdict.reason ?: "no URL set"}"
        val body = body("test", buildJsonObject { put("message", "Hello from Crema") })
        return withContext(io) {
            try {
                val status = post(target, body)
                if (status in 200..299) "Sent, the server answered $status" else "Failed: the server answered $status"
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                "Failed: ${e.message?.let { scrubUrls(it, target) } ?: e.javaClass.simpleName}"
            }
        }
    }

    private fun body(eventType: String, payload: JsonObject): String = buildJsonObject {
        put("type", eventType)
        put("payload", payload)
        put("timestamp", now())
    }.toString()

    private suspend fun post(url: String, body: String): Int =
        http.request(url) {
            method = HttpMethod.Post
            setBody(TextContent(body, ContentType.Application.Json))
        }.status.value

    /** The core's `webhook_target`; null (send nothing) when the bridge fails. */
    private fun target(s: WebhookSettingsUi, eventType: String): String? = runCatching {
        val input = WebhookTargetInput(enabled = s.enabled, url = s.url, events = s.events, eventType = eventType)
        json.decodeFromString(String.serializer().nullable, webhookTargetJson(json.encodeToString(WebhookTargetInput.serializer(), input)))
    }.getOrNull()

    private fun verdict(url: String): WebhookUrlVerdict = webhookUrlVerdict(url, json)

    companion object {
        /** Connect and read timeout, as web's 5 s. */
        const val TIMEOUT_MS = 5_000L
    }
}

/** The core's verdict on [url]; refused, with no reason, when the bridge fails. */
internal fun webhookUrlVerdict(url: String, json: Json): WebhookUrlVerdict = runCatching {
    json.decodeFromString(WebhookUrlVerdict.serializer(), webhookUrlVerdictJson(buildJsonObject { put("url", url) }.toString()))
}.getOrElse { WebhookUrlVerdict(allowed = false) }

/** Anything URL-shaped in a message: a scheme, then up to whitespace or a quote. */
private val URL_IN_TEXT = Regex("""[A-Za-z][A-Za-z0-9+.-]*://[^\s"'<>\]\[,]+""")

/** [url]'s origin, `scheme://host[:port]`, with no path, query, fragment or user info. */
internal fun urlOrigin(url: String): String {
    val scheme = url.substringBefore("://", missingDelimiterValue = "")
    val rest = url.substringAfter("://")
    val authority = rest.substring(0, rest.indexOfAny(charArrayOf('/', '?', '#')).takeIf { it >= 0 } ?: rest.length)
    val host = authority.substringAfterLast('@')
    return if (scheme.isEmpty()) host else "$scheme://$host"
}

/**
 * [message] with every URL cut to its origin, and [url]'s path and query
 * (should the message quote them bare) replaced by `…`: what a log or result
 * line may print. Null reads as "".
 */
internal fun scrubUrls(message: String?, url: String): String {
    var m = message.orEmpty()
    val rest = url.substringAfter("://")
    val tail = rest.indexOfAny(charArrayOf('/', '?', '#')).takeIf { it >= 0 }?.let { rest.substring(it) }.orEmpty()
    // [url]'s own tail first (whole, then the path, then the query), before the
    // URL pattern below, which stops at a comma: a tail with a comma in it
    // would otherwise leave its end behind (review-759).
    val parts = listOf(tail, tail.substringBefore('?').substringBefore('#'), tail.substringAfter('?', "").substringBefore('#'))
    for (part in parts.filter { it.length > 1 }.sortedByDescending { it.length }) m = m.replace(part, "…")
    return URL_IN_TEXT.replace(m) { urlOrigin(it.value) }
}
