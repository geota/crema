package coffee.crema.saver

import coffee.crema.core.SaverFeedContent
import coffee.crema.core.SaverFeedItem
import coffee.crema.core.SaverFeedLink
import coffee.crema.core.SaverFeedProblem
import coffee.crema.core.SaverFeedReading
import coffee.crema.core.SaverHeadline
import coffee.crema.core.SaverRecentHeadline
import coffee.crema.core.saverFeedCountJson
import coffee.crema.core.saverFeedDueMsJson
import coffee.crema.core.saverFeedJson
import coffee.crema.core.saverFeedLinkJson
import coffee.crema.core.saverFeedRefusalJson
import coffee.crema.core.saverFeedReplyMax
import coffee.crema.core.saverFeedRowJson
import coffee.crema.core.saverHeadlinesJson
import coffee.crema.core.saverRecentHeadlinesJson
import coffee.crema.core.saverWikipediaJson
import coffee.crema.core.saverWikipediaUrlJson
import coffee.crema.ui.coreJson
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer

/**
 * A feed the person added. [url] can hold a secret token: it is in the saver's
 * settings file and in backups, and never goes into a log, a report, a notice
 * or a screen, which name the feed or its [host]. [key] is what its reading is filed under.
 */
@Serializable
internal data class SaverFeed(val key: String, val url: String, val host: String, val name: String) {
    override fun toString() = "SaverFeed($host)"
}

/** Wikipedia's "In the news" beside the feeds' own keys, which are UUIDs. */
internal const val WIKIPEDIA_KEY = "wikipedia"

@Serializable
private data class ContentInput(val reply: String, val host: String)

@Serializable
private data class FeedDueInput(val readAtUnixMs: Long?, val nowUnixMs: Long)

@Serializable
private data class HeadlinesInput(val readings: List<SaverFeedReading>, val nowUnixMs: Long, val rotation: Long, val count: Int)

@Serializable
private data class RowInput(val items: List<SaverFeedItem>?, val readAt: String?, val problem: SaverFeedProblem?, val nowUnixMs: Long)

@Serializable
private data class CountInput(val items: List<SaverFeedItem>, val nowUnixMs: Long)

@Serializable
private data class RecentInput(val readings: List<SaverFeedReading>, val nowUnixMs: Long)

/**
 * The feeds over [SaverHttp] (#830, D5). The core checks the link and reads
 * the reply (`saver_feeds.rs`); this only carries them.
 */
internal class SaverFeedSource(private val http: SaverHttp = SaverHttp()) {
    fun link(pasted: String): SaverFeedLink = coreJson.decodeFromString(
        SaverFeedLink.serializer(), saverFeedLinkJson(coreJson.encodeToString(String.serializer(), pasted)),
    )

    /** [wasHttp]: it was pasted as http, so a server without https is "http only". */
    suspend fun feed(url: String, host: String, wasHttp: Boolean = false): SaverFeedContent {
        val reply = http.text(url, saverFeedReplyMax().toLong())
        if (reply is SaverReply.Failed && reply.noHttps && wasHttp) return failed(SaverFeedProblem.HttpOnly)
        return read(reply) { saverFeedJson(coreJson.encodeToString(ContentInput.serializer(), ContentInput(it, host))) }
    }

    /** Wikimedia asks its clients to name themselves in this header. */
    suspend fun wikipedia(nowMs: Long): SaverFeedContent {
        val url = coreJson.decodeFromString(String.serializer(), saverWikipediaUrlJson(nowMs.toString()))
        return read(http.text(url, saverFeedReplyMax().toLong(), mapOf("Api-User-Agent" to "crema-app"))) {
            saverWikipediaJson(coreJson.encodeToString(String.serializer(), it))
        }
    }

    private suspend fun read(reply: SaverReply, parse: (String) -> String): SaverFeedContent = when (reply) {
        is SaverReply.Failed -> failed(reply.problem)
        is SaverReply.Text -> withContext(Dispatchers.Default) {
            // A reply the core can't take is a bad feed, never a crash.
            runCatching { coreJson.decodeFromString(SaverFeedContent.serializer(), parse(reply.text)) }.getOrElse { failed(SaverFeedProblem.NotAFeed) }
        }
    }

    private fun failed(problem: SaverFeedProblem) = SaverFeedContent(name = "", items = emptyList(), problem = problem)
}

internal fun saverFeedDueMs(readAtMs: Long?, nowMs: Long): Long =
    saverFeedDueMsJson(coreJson.encodeToString(FeedDueInput.serializer(), FeedDueInput(readAtMs, nowMs))).toLong()

internal fun saverHeadlines(readings: List<SaverFeedReading>, nowMs: Long, rotation: Long, count: Int): List<SaverHeadline> {
    if (readings.isEmpty() || count <= 0) return emptyList()
    return runCatching {
        val input = coreJson.encodeToString(HeadlinesInput.serializer(), HeadlinesInput(readings, nowMs, rotation, count))
        coreJson.decodeFromString(ListSerializer(SaverHeadline.serializer()), saverHeadlinesJson(input))
    }.getOrDefault(emptyList())
}

/** The headlines read last, for Settings. A link opens in the browser and is never fetched here. */
internal fun saverRecentHeadlines(readings: List<SaverFeedReading>, nowMs: Long): List<SaverRecentHeadline> = coreJson.decodeFromString(
    ListSerializer(SaverRecentHeadline.serializer()),
    saverRecentHeadlinesJson(coreJson.encodeToString(RecentInput.serializer(), RecentInput(readings, nowMs))),
)

/** "20 items, newest 2 h ago". */
internal fun saverFeedCount(items: List<SaverFeedItem>, nowMs: Long): String = coreJson.decodeFromString(
    String.serializer(), saverFeedCountJson(coreJson.encodeToString(CountInput.serializer(), CountInput(items, nowMs))),
)

/** "20 items, newest 2 h ago · read 7:31", or what is wrong. */
internal fun saverFeedRow(reading: SaverFeedReading?, problem: SaverFeedProblem?, nowMs: Long): String {
    val input = RowInput(reading?.items, reading?.let { saverClockText(it.atUnixMs) }, problem, nowMs)
    return coreJson.decodeFromString(String.serializer(), saverFeedRowJson(coreJson.encodeToString(RowInput.serializer(), input)))
}

internal fun saverFeedRefusal(problem: SaverFeedProblem): String = coreJson.decodeFromString(
    String.serializer(), saverFeedRefusalJson(coreJson.encodeToString(SaverFeedProblem.serializer(), problem)),
)
