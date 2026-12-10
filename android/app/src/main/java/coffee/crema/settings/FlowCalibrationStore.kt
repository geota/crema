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
    enum class RestoreResult { Applied, Kept, Failed }

    constructor(context: Context) : this(context.filesDir)

    private val file get() = File(dir, FILE_NAME)
    private val quarantine get() = File(dir, QUARANTINE_FILE_NAME)

    // Keep the original bytes if the core rejected them and quarantine failed.
    // Only an explicit erase or a successful quarantine may lift this refusal.
    private var quarantineFailed = false

    suspend fun load(): String? = withContext(Dispatchers.IO) {
        (loadItem(file, what = null, open = true) { Json.parseToJsonElement(it); it } as? SafeLoad.Loaded)?.value
    }

    /** Whether the blob landed; ordinary learning saves may retry on the next shot. */
    suspend fun save(json: String): Boolean = inSaveOrder(file) {
        !quarantineFailed && runCatching { SafeFile.write(file, json) }.isSuccess
    }

    /** A declined merge must not read or save the core's potentially unloaded ledger. */
    suspend fun restore(
        blob: String,
        merge: Boolean,
        loadIntoCore: (String?) -> String,
        mergeIntoCore: (String) -> Boolean,
        readCore: () -> String,
        log: (String) -> Unit,
    ): RestoreResult {
        // Don't replace or merge into a core whose original ledger could not
        // be preserved. A replacement seed could otherwise clear that file.
        if (inSaveOrder(file) { quarantineFailed }) return RestoreResult.Failed
        if (merge) {
            if (!mergeIntoCore(blob)) {
                log("Flow calibration: the backup's ledger wasn't merged; this device keeps its own")
                return RestoreResult.Kept
            }
        } else {
            seed(loadIntoCore, log, blob)
        }
        return if (save(readCore())) RestoreResult.Applied else RestoreResult.Failed
    }

    /** Delete the ledger, its backup and any quarantined copy (Erase all data). */
    suspend fun erase() {
        inSaveOrder(file) {
            if (SafeFile.erase(file)) quarantineFailed = false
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
            val kept = inSaveOrder(file) {
                val copied = runCatching {
                    SafeFile.write(quarantine, raw, keepBackup = false)
                    file.delete()
                }.isSuccess
                quarantineFailed = !copied
                copied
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
