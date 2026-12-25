package coffee.crema.settings

import android.content.Context
import coffee.crema.core.SawModelLoad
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
 * File persistence for the core's learned SAW drip model
 * (`de1_domain::saw_learning`, an opaque JSON blob) — same file-JSON
 * pattern as the other stores. The core owns the shape; this store never
 * parses it. Seeded into the core at startup, saved after every shot.
 *
 * A stored blob that no longer parses is QUARANTINED rather than lost (port
 * of Decenza 95146a0c, `loadSawMap`): the core starts a fresh model and hands
 * back the raw text, and [seed] copies it verbatim to [QUARANTINE_FILE_NAME]
 * before deleting the store, so the next save cannot overwrite the only
 * copy. Newest capture wins, as in Decenza; the file's own mtime records
 * when. No UI — the bytes are kept for manual recovery and a warning is
 * logged.
 */
class SawModelStore(private val dir: File) {
    constructor(context: Context) : this(context.filesDir)

    private val file get() = File(dir, FILE_NAME)
    private val quarantine get() = File(dir, QUARANTINE_FILE_NAME)

    // Saves are refused until [seed] has loaded and decoded the stored blob and
    // settled any quarantine, all in save order: a save queued before then could
    // replace a corrupt original (and then its .bak) that was never set aside.
    // A failed quarantine keeps the refusal; only an explicit erase or a later
    // clean seed may lift it.
    private var seeded = false

    suspend fun load(): String? = withContext(Dispatchers.IO) { loadNow() }

    private fun loadNow(): String? =
        // Decoded as JSON, so a partial temp file falls through to the backup,
        // and a file that isn't JSON at all (zero-filled by a kill, #576) is
        // moved aside as `.corrupt-<ms>` before a save of the fresh model could
        // replace it. Logged only, like the core's own quarantine below.
        (loadItem(file, what = null, open = true) { Json.parseToJsonElement(it); it } as? SafeLoad.Loaded)?.value

    suspend fun save(json: String) {
        inSaveOrder<Unit>(file) {
            if (seeded) runCatching { SafeFile.write(file, json) }
        }
    }

    /** Delete the model, its backup and any quarantined copy (Erase all data). */
    suspend fun erase() {
        inSaveOrder(file) {
            if (eraseStore(file)) seeded = true
            eraseStore(quarantine)
        }
    }

    /**
     * Load the stored blob into the core via [loadIntoCore] (the bridge's
     * `loadSawModelJson`, which returns a JSON `SawModelLoad`) and quarantine
     * it if the core reports it corrupt. [log] receives the warning. The
     * load, the core's decode and the quarantine run as one turn of the save
     * order, and saves stay refused until it has run.
     */
    suspend fun seed(loadIntoCore: (String?) -> String, log: (String) -> Unit): SawModelLoad {
        val (outcome, kept) = inSaveOrder(file) {
            // Any throw below leaves saves refused: fail closed.
            seeded = false
            val outcome = decode(loadIntoCore(loadNow()))
            val kept = outcome !is SawModelLoad.Corrupt || runCatching {
                SafeFile.write(quarantine, outcome.content.raw, keepBackup = false)
                file.delete()
            }.isSuccess
            seeded = kept
            outcome to kept
        }
        if (outcome is SawModelLoad.Corrupt) {
            val raw = outcome.content.raw
            val error = outcome.content.error
            log(
                if (kept) {
                    "SAW model corrupt ($error) — ${raw.length} chars quarantined at " +
                        "$QUARANTINE_FILE_NAME, learning starts fresh"
                } else {
                    // Leave the original in place: it is still the only copy.
                    "SAW model corrupt ($error) — quarantine write failed"
                },
            )
        }
        return outcome
    }

    companion object {
        const val FILE_NAME = "sawModel.json"
        const val QUARANTINE_FILE_NAME = "sawModel.corrupt.json"

        private val json = Json { ignoreUnknownKeys = true }

        /** Decode the bridge's `SawModelLoad`; anything unreadable is Absent. */
        fun decode(outcome: String): SawModelLoad =
            runCatching { json.decodeFromString<SawModelLoad>(outcome) }
                .getOrDefault(SawModelLoad.Absent)
    }
}
