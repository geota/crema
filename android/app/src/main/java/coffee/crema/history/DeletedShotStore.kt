package coffee.crema.history

import android.content.Context
import coffee.crema.core.DeletedShot
import coffee.crema.core.DeletingShot
import coffee.crema.core.RecordDeletedInput
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.eraseStore
import coffee.crema.persist.inSaveOrder
import coffee.crema.persist.loadStore
import coffee.crema.persist.saveStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import java.io.File
import coffee.crema.core.recordDeletedShotsJson as coreRecordDeletedShots

/*
 * The deleted-shots ledger (#723): what keeps a deleted shot deleted when the
 * same archive is imported again. Android removes a deleted shot's row, so an
 * import (which knows a shot by its completion time to the second and its bag)
 * has nothing to match; every delete adds an entry here instead (the core's
 * `record_deleted_shots`: one per key, newest first, capped), and the import
 * reads the entries with the live rows. Web keeps the same ledger.
 *
 * On this device only (`filesDir/deletedShots.json`), cleared by Erase all
 * data, and not in backups for now.
 */

private val ledgerJson = Json { ignoreUnknownKeys = true }
private val ledgerSerializer = ListSerializer(DeletedShot.serializer())

/**
 * [ledger] with [deleted] added at [nowMs]: the core's rule. A failed core
 * call (never expected: the input is this app's own type) keeps [ledger].
 * [core] is the UniFFI `recordDeletedShotsJson` (injectable for JVM tests).
 */
fun recordDeletedShots(
    ledger: List<DeletedShot>,
    deleted: List<DeletingShot>,
    nowMs: Long,
    core: (String) -> String = ::coreRecordDeletedShots,
    /** A backup's entries (#944): the core holds each time to [nowMs] at most. */
    restored: List<DeletedShot> = emptyList(),
): List<DeletedShot> = runCatching {
    val input = ledgerJson.encodeToString(RecordDeletedInput.serializer(), RecordDeletedInput(ledger, deleted, nowMs, restored))
    ledgerJson.decodeFromString(ledgerSerializer, core(input))
}.getOrDefault(ledger)

/** The deleting shape of [row]: its completion time, its bag's name and its id. */
fun ShotMeta.deleting(): DeletingShot = DeletingShot(completedAt = completedAtMs, beanName = bean?.name, shotId = id)

/** File-backed ledger (`filesDir/deletedShots.json`). */
class DeletedShotStore(private val context: Context) {
    private val file get() = File(context.filesDir, FILE_NAME)

    /**
     * The entries (none when absent), or null when the file couldn't be read:
     * then the ledger may be missing deletes, and a Merge must not run (#1013).
     */
    suspend fun load(): List<DeletedShot>? = withContext(Dispatchers.IO) {
        when (val outcome = loadStore(file, WHAT) { ledgerJson.decodeFromString(ledgerSerializer, it) }) {
            is SafeLoad.Loaded -> outcome.value
            SafeLoad.Absent -> emptyList()
            is SafeLoad.Corrupt, is SafeLoad.Unavailable -> null
        }
    }

    /**
     * Persist the ledger [current] gives when the write runs (saveStore keeps
     * the writes in call order, so the last one is the newest); whether it landed.
     */
    suspend fun save(current: () -> List<DeletedShot>): Boolean =
        saveStore(file, WHAT) { ledgerJson.encodeToString(ledgerSerializer, current()) }

    /** Delete the file and every copy of it (Erase all data). */
    suspend fun erase() {
        inSaveOrder(file) { eraseStore(file) }
    }

    internal companion object {
        const val WHAT = "deleted shots list"
        const val FILE_NAME = "deletedShots.json"
    }
}
