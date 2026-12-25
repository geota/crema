package coffee.crema.saver

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import java.util.UUID

/*
 * The saver's headlines in a backup (#830, D5): whether they are on, the
 * Wikipedia switch, how many at a time, and the feeds added. A feed's link is
 * written as it is, secret token included: a backup is for restoring your own
 * things. The rest of the saver stays out: its photos and the weather's place
 * belong to this device. So do the feeds' keys and what was read of them.
 */

/** These settings for a backup, or null when headlines were never set up here. */
internal fun SaverPrefs.headlinesForBackup(): JsonObject? {
    val d = SaverPrefs()
    if (headlinesOn == d.headlinesOn && wikipediaOn == d.wikipediaOn && headlinesAtOnce == d.headlinesAtOnce && feeds.isEmpty()) return null
    return buildJsonObject {
        put("on", headlinesOn)
        put("wikipedia", wikipediaOn)
        put("atOnce", headlinesAtOnce)
        putJsonArray("feeds") {
            for (feed in feeds) add(buildJsonObject { put("url", feed.url); put("name", feed.name) })
        }
    }
}

/**
 * These settings with a backup's [headlines] over them. A field that can't be
 * read is its default. Each link passes the same check as a pasted one
 * ([link]), and one that doesn't is left out. A feed this device already has
 * keeps its key, and so its last headlines.
 */
internal fun SaverPrefs.withHeadlinesFrom(headlines: JsonObject, link: (String) -> coffee.crema.core.SaverFeedLink): SaverPrefs {
    fun value(from: JsonObject, key: String) = from[key] as? JsonPrimitive
    fun text(from: JsonObject, key: String) = value(from, key)?.takeIf { it.isString }?.content
    val d = SaverPrefs()
    val restored = (headlines["feeds"] as? JsonArray).orEmpty().filterIsInstance<JsonObject>().mapNotNull { row ->
        val checked = link(text(row, "url") ?: return@mapNotNull null)
        val url = checked.url ?: return@mapNotNull null
        val host = checked.host ?: return@mapNotNull null
        val name = text(row, "name").orEmpty()
            .filterNot { it.isISOControl() || it.category == CharCategory.FORMAT }.trim().take(40)
        SaverFeed(feeds.firstOrNull { it.url == url }?.key ?: UUID.randomUUID().toString(), url, host, name.ifEmpty { host })
    }
    return copy(
        headlinesOn = value(headlines, "on")?.booleanOrNull ?: d.headlinesOn,
        wikipediaOn = value(headlines, "wikipedia")?.booleanOrNull ?: d.wikipediaOn,
        headlinesAtOnce = value(headlines, "atOnce")?.intOrNull ?: d.headlinesAtOnce,
        feeds = restored.distinctBy { it.url },
    ).normalized()
}
