package coffee.crema.settings

import android.content.Context
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.eraseStore
import coffee.crema.persist.inSaveOrder
import coffee.crema.persist.loadStore
import coffee.crema.persist.saveStore
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import java.io.File

/**
 * The steam calibration and the recorded stops (#848), on this device: one
 * JSON document owned by the core (`de1_domain::SteamCalibrationDoc`), keyed
 * by the DE1's serial. The core leaves a DE1 whose serial reads 0 out of it.
 *
 * The points are the user's own work, so this follows the library stores and
 * not the learned models: no save before [seed] has the document in the core
 * (it would replace the file with an empty one), and a file that can't be
 * read is kept aside and said so. Device-local: no backup carries it.
 */
class SteamCalibrationStore(dir: File) {
    constructor(context: Context) : this(context.filesDir)

    private val file = File(dir, FILE_NAME)

    /** Load the stored document into the core with [loadIntoCore], then let saves run. */
    suspend fun seed(loadIntoCore: (String?) -> Unit) = inSaveOrder(file) {
        val stored = loadStore(file, WHAT, open = false) { raw -> raw.also { Json.parseToJsonElement(it).jsonObject } }
        loadIntoCore((stored as? SafeLoad.Loaded)?.value)
        // A file that couldn't be read for now keeps its saves refused.
        if (stored !is SafeLoad.Unavailable) SafeFile.openSaves(file)
    }

    /** Save what [document] reads when this save's turn comes: never older than an earlier save. */
    suspend fun save(document: () -> String): Boolean = saveStore(file, WHAT, encode = document)

    /** Delete the document and every copy of it (Erase all data); true when nothing is left. */
    suspend fun erase(): Boolean = inSaveOrder(file) { eraseStore(file) }

    companion object {
        const val FILE_NAME = "steamCalibration.json"
        private const val WHAT = "steam calibration"
    }
}
