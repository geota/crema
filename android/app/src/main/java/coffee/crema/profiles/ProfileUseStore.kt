package coffee.crema.profiles

import android.content.Context
import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json

/**
 * When each profile was last loaded on Brew (Unix ms), for the library's
 * Recent sort (#623, the default on both shells; web keeps the same stamp on
 * its profiles as `lastUsed`). Per device and not in a backup, like web's
 * stamp on this device. Erase all data clears it.
 */
class ProfileUseStore(context: Context) {
    private val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    private val codec = MapSerializer(String.serializer(), Long.serializer())

    /** The stamps, or none when absent or unreadable. */
    fun load(): Map<String, Long> =
        prefs.getString(KEY, null)?.let { runCatching { Json.decodeFromString(codec, it) }.getOrNull() }.orEmpty()

    /** Stamp [id] as loaded at [atMs]; the stamps after it. */
    fun stamp(id: String, atMs: Long): Map<String, Long> {
        val next = load() + (id to atMs)
        prefs.edit().putString(KEY, Json.encodeToString(codec, next)).apply()
        return next
    }

    /** Forget every stamp (Erase all data): the whole file, which holds nothing else. */
    fun erase() {
        prefs.edit().clear().apply()
    }

    private companion object {
        const val PREFS = "crema.profileUse"
        const val KEY = "lastUsedMs"
    }
}
