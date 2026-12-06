package coffee.crema.visualizer

import coffee.crema.net.HttpClients
import coffee.crema.net.unwrapNotSent
import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.request.header
import io.ktor.client.request.request
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpMethod
import io.ktor.http.content.TextContent
import io.ktor.http.withCharset
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.io.Closeable

/*
 * The authenticated Visualizer API client — the Android `visualizerCall`
 * (web `$lib/services/visualizer-call.ts`): one entry point, the same error
 * taxonomy (401 → auth, 402 or a 403 naming Premium → premium-gated, 404 →
 * not-found, transport → network), JSON bodies in and out over Ktor on OkHttp (HttpURLConnection
 * — and so ktor-client-android — can't send the PATCH verb shot-edit sync
 * needs).
 *
 * Retries are the shared policy's (`net/HttpClients.kt`): GETs are retried on
 * 5xx / 408 and transport failures, but not on 429: every request is paced
 * ([pacer]) and a 429 sets the pacer's cooldown, which the caller waits out
 * (a pull run sits it out, anything else backs off). POST / PATCH carry no safe-resend
 * marker, so they are retried only when the request provably never reached
 * the server (a failed DNS lookup or connect) — never after a response or a
 * maybe-sent failure, since a re-POST could duplicate a shot.
 *
 * Token freshness (proactive refresh + the one-shot 401 retry) lives in
 * [VisualizerSync.withFreshToken], which owns the store — this client is
 * stateless per call.
 */

/** Visualizer API base (one SaaS; no self-hosting story). */
const val API_BASE = "https://visualizer.coffee/api"

/** A 2xx whose body isn't JSON: a captive portal's page looks like this. */
const val MALFORMED_BODY = "Visualizer returned a malformed body"

/** Why an upload refused a replayed shot (#488 batch 6), on every destination. */
const val REPLAY_NOT_UPLOADED = "A replay stays on this device"

/** The closed error union (web `VisualizerCallError`). */
sealed class VisualizerError(message: String) : Exception(message) {
    /** 401 — token invalid/expired beyond refresh. */
    class Auth : VisualizerError("Not signed in to Visualizer")

    /** 402, or a 403 naming Premium: a premium-gated endpoint on a free account. */
    class PremiumGated : VisualizerError("Requires a Visualizer premium account")

    /** 404 — the resource is gone server-side. */
    class NotFound : VisualizerError("Not found on Visualizer")

    /** Transport failure or malformed body — worth retrying later. */
    class Network(message: String) : VisualizerError(message)

    /** Any other non-2xx, with the reply body (the quota 422 and a 403 are told apart by it). */
    class Http(val status: Int, message: String, val body: String = "") : VisualizerError(message)

    /**
     * A machine shot with no telemetry, refused before any request: Visualizer
     * would take it as `elapsed: 0`, and the row would count as uploaded.
     * Terminal for the queue; the row stays unsynced, so a later pass offers it.
     */
    class NoSeries : VisualizerError("This shot has no telemetry to upload")

    /** A replay of a capture (#488 batch 6): a copy of a shot the user already
     *  has, kept in History but never uploaded. Refused before any request. */
    class Replay : VisualizerError(REPLAY_NOT_UPLOADED)

    /** The shot was deleted while its upload waited, so nothing was sent. */
    class RowDeleted : VisualizerError("This shot was deleted")
}

class VisualizerClient(
    private val json: Json,
    /** Tests inject a MockEngine / a test OkHttp engine; null → the shared OkHttp engine. */
    engine: HttpClientEngine? = null,
    /** The retry policy's first backoff (tests shrink it). */
    retryBaseDelayMs: Long = HttpClients.RETRY_BASE_DELAY_MS,
    /** Tests only: the API base (a local `http://` stub, with cleartext allowed). */
    private val apiBase: String = API_BASE,
) : Closeable {

    private val http = HttpClients.create(
        connectTimeoutMs = 15_000,
        socketTimeoutMs = 30_000,
        engine = engine,
        retryBaseDelayMs = retryBaseDelayMs,
        httpsOnly = apiBase == API_BASE,
        retryRateLimited = false,
    )

    /** The request pacer, set by [VisualizerSync] when it owns this client; null = unpaced. */
    @Volatile var pacer: Pacer? = null

    override fun close() = http.close()

    /**
     * One authenticated request. Returns the parsed JSON body for a 2xx (null
     * for 204 / empty); throws a [VisualizerError] otherwise.
     */
    suspend fun request(
        method: String,
        path: String,
        accessToken: String,
        body: JsonElement? = null,
    ): JsonElement? = withContext(Dispatchers.IO) {
        pacer?.take()
        val (status, text) = try {
            val res = http.request("$apiBase$path") {
                this.method = HttpMethod.parse(method)
                header(HttpHeaders.Authorization, "Bearer $accessToken")
                header(HttpHeaders.Accept, "application/json")
                header(HttpHeaders.UserAgent, "crema-android")
                if (body != null) {
                    setBody(TextContent(json.encodeToString(JsonElement.serializer(), body), JSON_UTF8))
                }
            }
            res.status.value to res.bodyAsText(Charsets.UTF_8)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            throw VisualizerError.Network("Couldn't reach Visualizer: ${e.unwrapNotSent().message}")
        }
        when {
            status == 401 -> throw VisualizerError.Auth()
            status == 402 -> throw VisualizerError.PremiumGated()
            status == 403 -> throw forbidden(text)
            status == 404 -> throw VisualizerError.NotFound()
            status == 429 -> {
                // Every call waits it out: a minute first, as the core's schedule says.
                pacer?.noteRateLimited(coffee.crema.core.retryBackoffMs(429.toUShort(), 0u, kotlin.random.Random.nextDouble()).toLong())
                throw VisualizerError.Http(status, "Visualizer HTTP $status", text)
            }
            status !in 200..299 -> throw VisualizerError.Http(status, "Visualizer HTTP $status", text)
            text.isBlank() -> null
            else -> runCatching { json.parseToJsonElement(text) }
                .getOrElse { throw VisualizerError.Network(MALFORMED_BODY) }
        }
    }

    /**
     * What a 403's body means (core `classify_sync_failure`). Only a reply naming
     * Premium reads as Premium: a 403 is also a row on another account, or an
     * account that's blocked.
     */
    private fun forbidden(body: String): VisualizerError {
        val failure = json.parseToJsonElement(
            coffee.crema.core.classifySyncFailure("visualizer", "call", 403u, body, null, 0L),
        ).jsonObject
        val reason = failure["details"]?.jsonObject?.get("reason")?.jsonPrimitive?.contentOrNull
        val message = when (failure["kind"]?.jsonPrimitive?.contentOrNull) {
            "NeedsPremium" -> return VisualizerError.PremiumGated()
            "AccountBlocked" -> when (reason) {
                "Disabled" -> "This Visualizer account is disabled"
                "Unconfirmed" -> "Confirm your email at visualizer.coffee first"
                else -> "Visualizer needs more access. Please sign in again"
            }
            else -> "Visualizer refused this: it isn't on your account"
        }
        return VisualizerError.Http(403, message, body)
    }

    /** `GET /api/me` → the account projection (defensive field reads). */
    suspend fun fetchAccount(accessToken: String): VisualizerAccount {
        val obj = request("GET", "/me", accessToken)?.jsonObject
            ?: throw VisualizerError.Network("Empty /me response")
        fun str(k: String) = obj[k]?.jsonPrimitive?.contentOrNull
        return VisualizerAccount(
            id = str("id") ?: "",
            name = str("name") ?: str("email") ?: "Visualizer user",
            public = str("public")?.toBoolean() ?: false,
            avatarUrl = str("avatar_url") ?: "",
        )
    }

    /**
     * The account's Premium tier — a port of the web `BeanSync` probe
     * (`probePremium`, run by its `testConnection`): `POST /api/roasters` with
     * a sentinel name (roaster writes are Premium-gated), then delete it.
     * 2xx → true, premium-gated → false, any other failure → null (inconclusive).
     * A failed cleanup is non-fatal (the web's next full bean sync tidies the
     * sentinel). A 401 still throws [VisualizerError.Auth] so the caller's
     * token refresh can retry.
     */
    suspend fun probePremium(accessToken: String, nowMs: Long = System.currentTimeMillis()): Boolean? {
        val created = try {
            request(
                "POST",
                "/roasters",
                accessToken,
                buildJsonObject {
                    put(
                        "roaster",
                        buildJsonObject {
                            put("name", "$PREMIUM_PROBE_PREFIX$nowMs")
                            put("website", JsonNull)
                            put("canonical_roaster_id", JsonNull)
                        },
                    )
                },
            )
        } catch (_: VisualizerError.PremiumGated) {
            return false
        } catch (e: VisualizerError) {
            if (e is VisualizerError.Auth) throw e
            return null
        }
        val id = (created as? JsonObject)?.get("id")?.jsonPrimitive?.contentOrNull
        if (id != null) {
            try {
                request("DELETE", "/roasters/$id", accessToken)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                // Non-fatal: left for the next full bean sync to reconcile.
            }
        }
        return true
    }

    /**
     * `GET /api/canonical_coffee_bags?q=…&items=…` — the Visualizer catalogue
     * search (open to free and Premium accounts). Returns the raw body; the
     * core parses it (`parse_catalogue_coffee_bags`).
     */
    suspend fun searchCanonicalCoffeeBags(accessToken: String, query: String, items: Int = CATALOGUE_PAGE_SIZE): JsonElement? {
        val q = java.net.URLEncoder.encode(query, Charsets.UTF_8.name())
        return request("GET", "/canonical_coffee_bags?q=$q&items=$items", accessToken)
    }

    /**
     * `GET /api/canonical_roasters?q=…&items=…` — the catalogue's roasters (open
     * to every account). Returns the raw body; the core parses it
     * (`parse_catalogue_roasters`).
     */
    suspend fun searchCanonicalRoasters(accessToken: String, query: String, items: Int = CATALOGUE_PAGE_SIZE): JsonElement? {
        val q = java.net.URLEncoder.encode(query, Charsets.UTF_8.name())
        return request("GET", "/canonical_roasters?q=$q&items=$items", accessToken)
    }

    /**
     * `POST /api/shots/upload` with the community-v2 payload. Returns the new
     * Visualizer shot id.
     */
    suspend fun uploadShot(accessToken: String, payload: JsonObject): String {
        val res = request("POST", "/shots/upload", accessToken, payload)?.jsonObject
            ?: throw VisualizerError.Network("Visualizer accepted the shot but returned no body")
        return res["id"]?.jsonPrimitive?.contentOrNull
            ?: throw VisualizerError.Network("Visualizer accepted the shot but returned no id")
    }

    /** One row of `GET /api/shots` — the fields the pull walk needs. */
    data class ShotSummary(val id: String, val clockSec: Long, val updatedAtSec: Long)

    /**
     * `GET /api/shots?page=…&items=…&sort=updated_at` — newest-updated first,
     * so the pull walk can stop at the cursor. Returns the summaries + total
     * page count.
     */
    suspend fun listShots(accessToken: String, page: Int, items: Int): Pair<List<ShotSummary>, Int> {
        val body = request("GET", "/shots?page=$page&items=$items&sort=updated_at", accessToken)?.jsonObject
            ?: return emptyList<ShotSummary>() to 1
        val data = (body["data"] as? kotlinx.serialization.json.JsonArray) ?: return emptyList<ShotSummary>() to 1
        val summaries = data.mapNotNull { el ->
            val o = el as? JsonObject ?: return@mapNotNull null
            val id = o["id"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
            ShotSummary(
                id = id,
                clockSec = o["clock"]?.jsonPrimitive?.contentOrNull?.toDoubleOrNull()?.toLong() ?: 0L,
                updatedAtSec = o["updated_at"]?.jsonPrimitive?.contentOrNull?.toDoubleOrNull()?.toLong() ?: 0L,
            )
        }
        val pages = body["paging"]?.jsonObject?.get("pages")?.jsonPrimitive?.contentOrNull?.toIntOrNull() ?: 1
        return summaries to pages
    }

    /** `GET /api/shots/{id}` — the full detail, passed VERBATIM to the core. */
    /** One page of `GET /shots`, for the pull run: the rows, the list's count and pages. */
    data class ListPage(val rows: List<ShotSummary>, val count: Int, val pages: Int)

    /**
     * `GET /api/shots?page=…&items=…&sort=updated_at[&updated_after=…]`
     * (strict `>`, unix s). A body that isn't a list is a portal's page, and
     * throws [MALFORMED_BODY].
     */
    suspend fun listShotsPage(accessToken: String, page: Int, items: Int, updatedAfter: Long?): ListPage {
        val after = updatedAfter?.let { "&updated_after=$it" }.orEmpty()
        val body = request("GET", "/shots?page=$page&items=$items&sort=updated_at$after", accessToken) as? JsonObject
        val data = body?.get("data") as? kotlinx.serialization.json.JsonArray
            ?: throw VisualizerError.Network(MALFORMED_BODY)
        val rows = data.mapNotNull { el ->
            val o = el as? JsonObject ?: return@mapNotNull null
            val id = o["id"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
            ShotSummary(
                id = id,
                clockSec = o["clock"]?.jsonPrimitive?.contentOrNull?.toDoubleOrNull()?.toLong() ?: 0L,
                updatedAtSec = o["updated_at"]?.jsonPrimitive?.contentOrNull?.toDoubleOrNull()?.toLong() ?: 0L,
            )
        }
        val paging = body["paging"] as? JsonObject
        fun num(k: String) = (paging?.get(k) as? JsonPrimitive)?.contentOrNull?.toIntOrNull()
        return ListPage(rows, num("count") ?: rows.size, num("pages") ?: 1)
    }

    suspend fun fetchShotDetail(accessToken: String, id: String): JsonElement =
        request("GET", "/shots/$id", accessToken)
            ?: throw VisualizerError.Network("Empty shot detail")

    /** `PATCH /api/shots/{id}` with a `{"shot": {…}}` envelope; the reply
     *  (its confirmed `tags`, which a tag push settles on), or null. */
    suspend fun patchShot(accessToken: String, visualizerId: String, shotBody: JsonObject): JsonElement? =
        request(
            "PATCH",
            "/shots/$visualizerId",
            accessToken,
            kotlinx.serialization.json.buildJsonObject { put("shot", shotBody) },
        )
}

/** Name prefix of the sentinel roaster [VisualizerClient.probePremium] creates and deletes (the web's too). */
internal const val PREMIUM_PROBE_PREFIX = "__crema_premium_probe_"

/** Rows per catalogue search (web `CATALOGUE_PAGE_SIZE`). */
const val CATALOGUE_PAGE_SIZE = 10

/** What OkHttp sent for a JSON String body: `application/json; charset=utf-8`. */
private val JSON_UTF8 = ContentType.Application.Json.withCharset(Charsets.UTF_8)
