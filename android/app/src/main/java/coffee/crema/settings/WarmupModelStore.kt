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
 * File persistence for the core's learned warm-ups (#671, time to ready): an
 * opaque JSON blob keyed by the DE1's serial, owned by the core
 * (`de1_domain::warmup::WarmupModel`). Seeded into the core at startup, saved
 * on each `WarmupModelChanged`.
 *
 * Device-local: it describes this install's machines, so the in-app backup
 * never carries it (nothing adds it there). An unparsable blob loads empty in
 * the core, and the next warm-up writes a fresh one: no quarantine, the rows
 * are cheap to learn again.
 */
class WarmupModelStore(private val dir: File) {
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

    /** Delete the model and its backup (Erase all data). */
    suspend fun erase() {
        inSaveOrder(file) { eraseStore(file) }
    }

    companion object {
        const val FILE_NAME = "warmupModel.json"
    }
}
