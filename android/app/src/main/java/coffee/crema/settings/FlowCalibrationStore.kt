package coffee.crema.settings

import android.content.Context
import coffee.crema.core.SawModelLoad
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.StoreHealth
import coffee.crema.persist.Stores
import coffee.crema.persist.eraseStore
import coffee.crema.persist.healthOf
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

    // Saves are refused until a seed has loaded and decoded the stored blob and
    // settled any quarantine, all in save order: a save queued before then could
    // replace a corrupt original (and then its .bak) that was never set aside.
    // A failed quarantine keeps the refusal; only an explicit erase or a later
    // clean seed may lift it.
    private var seeded = false

    suspend fun load(): String? = withContext(Dispatchers.IO) { loadNow() }

    private fun loadNow(): String? {
        val outcome = loadItem(file, what = null, open = true) { Json.parseToJsonElement(it); it }
        // Its health for a restore's plan, as web reports it: a ledger the seed
        // kept aside stays damaged for the session.
        if (Stores.health(file) != StoreHealth.DAMAGED) Stores.noteHealth(file, healthOf(outcome))
        return (outcome as? SafeLoad.Loaded)?.value
    }

    /** Whether the blob landed; ordinary learning saves may retry on the next shot. */
    suspend fun save(json: String): Boolean = inSaveOrder(file) {
        seeded && runCatching { SafeFile.write(file, json) }.isSuccess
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
        // Don't replace or merge into a core that hasn't been seeded, or whose
        // original ledger could not be preserved. A replacement seed could
        // otherwise clear that file.
        if (!inSaveOrder(file) { seeded }) return RestoreResult.Failed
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
            if (eraseStore(file)) seeded = true
            eraseStore(quarantine)
        }
    }

    /**
     * Load [blob] (the stored one by default, or a restored backup's) into the
     * core via [loadIntoCore] (the bridge's `loadFlowCalibrationJson`) and
     * quarantine it if the core reports it corrupt. [log] receives the warning.
     * The load, the core's decode and the quarantine run as one turn of the
     * save order, and saves stay refused until it has run.
     */
    suspend fun seed(
        loadIntoCore: (String?) -> String,
        log: (String) -> Unit,
        blob: String? = null,
    ): SawModelLoad {
        val (outcome, kept) = inSaveOrder(file) {
            // Any throw below leaves saves refused: fail closed.
            seeded = false
            val outcome = SawModelStore.decode(loadIntoCore(blob ?: loadNow()))
            if (outcome is SawModelLoad.Corrupt) Stores.noteHealth(file, StoreHealth.DAMAGED)
            val kept = outcome !is SawModelLoad.Corrupt || runCatching {
                SafeFile.write(quarantine, outcome.content.raw, keepBackup = false)
                file.delete()
            }.isSuccess
            seeded = kept
            outcome to kept
        }
        if (outcome is SawModelLoad.Corrupt) {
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
