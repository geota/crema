package coffee.crema.settings

import android.content.Context
import coffee.crema.core.SawModelLoad
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.inSaveOrder
import coffee.crema.persist.loadItem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import java.io.File

/**
 * File persistence for the core's flow-calibration ledger (#673,
 * `de1_domain::flow_calibration`, an opaque JSON blob keyed by DE1 serial) —
 * the [SawModelStore] pattern. Seeded into the core at startup, saved after
 * every shot, carried in backups. Measure only: nothing here reaches the DE1.
 *
 * A stored blob that no longer parses is quarantined at
 * [QUARANTINE_FILE_NAME] before the store is deleted, as the SAW model's is.
 */
class FlowCalibrationStore(private val dir: File) {
    constructor(context: Context) : this(context.filesDir)

    private val file get() = File(dir, FILE_NAME)
    private val quarantine get() = File(dir, QUARANTINE_FILE_NAME)

    suspend fun load(): String? = withContext(Dispatchers.IO) {
        (loadItem(file, what = null, open = true) { Json.parseToJsonElement(it); it } as? SafeLoad.Loaded)?.value
    }

    suspend fun save(json: String) {
        inSaveOrder(file) {
            runCatching { SafeFile.write(file, json) }
        }
    }

    /** Delete the ledger, its backup and any quarantined copy (Erase all data). */
    suspend fun erase() {
        inSaveOrder(file) {
            SafeFile.erase(file)
            SafeFile.erase(quarantine)
        }
    }

    /**
     * Load [blob] (the stored one by default, or a restored backup's) into the
     * core via [loadIntoCore] (the bridge's `loadFlowCalibrationJson`) and
     * quarantine it if the core reports it corrupt. [log] receives the warning.
     */
    suspend fun seed(
        loadIntoCore: (String?) -> String,
        log: (String) -> Unit,
        blob: String? = null,
    ): SawModelLoad {
        val outcome = SawModelStore.decode(loadIntoCore(blob ?: load()))
        if (outcome is SawModelLoad.Corrupt) {
            val raw = outcome.content.raw
            val kept = withContext(Dispatchers.IO) {
                runCatching {
                    SafeFile.write(quarantine, raw, keepBackup = false)
                    file.delete()
                }.isSuccess
            }
            log(
                if (kept) {
                    "Flow calibration corrupt (${outcome.content.error}) — quarantined at " +
                        "$QUARANTINE_FILE_NAME, the ledger starts fresh"
                } else {
                    "Flow calibration corrupt (${outcome.content.error}) — quarantine write failed"
                },
            )
        }
        return outcome
    }

    companion object {
        const val FILE_NAME = "flowCalibration.json"
        const val QUARANTINE_FILE_NAME = "flowCalibration.corrupt.json"

        /** Rows in [blob] across machines (a restore plan's `flowCalibrationRows`). */
        fun rowCount(blob: String?): Int {
            val machines = blob?.let { runCatching { Json.parseToJsonElement(it) }.getOrNull() }
                ?.let { (it as? JsonObject)?.get("machines") as? JsonObject } ?: return 0
            return machines.values.sumOf { ((it as? JsonObject)?.get("rows") as? JsonArray)?.size ?: 0 }
        }
    }
}
