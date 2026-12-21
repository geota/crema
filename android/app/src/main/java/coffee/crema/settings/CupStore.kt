package coffee.crema.settings

import android.content.Context
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.eraseStore
import coffee.crema.persist.inSaveOrder
import coffee.crema.persist.loadItem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import java.io.File

/**
 * File persistence for this cup (#659, #662): the core's `CupState` blob (the
 * one-off changes, their profile, the dose reading), saved on each
 * `CupChanged` until the cup ends and seeded into the core at startup.
 *
 * Device-local: the in-app backup never carries it (nothing adds it there).
 * An unparsable blob starts an empty cup in the core: the changes are
 * one-offs, so no stored data is lost.
 */
class CupStore(private val dir: File) {
    constructor(context: Context) : this(context.filesDir)

    private val file get() = File(dir, FILE_NAME)

    suspend fun load(): String? = withContext(Dispatchers.IO) {
        (loadItem(file, what = null, open = true) { Json.parseToJsonElement(it); it } as? SafeLoad.Loaded)?.value
    }

    suspend fun save(json: String) {
        inSaveOrder(file) {
            runCatching { SafeFile.write(file, json) }
        }
    }

    /** Delete the cup and its backup (Erase all data). */
    suspend fun erase() {
        inSaveOrder(file) { eraseStore(file) }
    }

    companion object {
        const val FILE_NAME = "cup.json"
    }
}
