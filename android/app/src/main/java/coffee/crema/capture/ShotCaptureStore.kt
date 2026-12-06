package coffee.crema.capture

import android.content.Context
import coffee.crema.persist.SafeFile
import java.io.File

/**
 * One replayable BLE capture per shot (#645, X9), as web keeps in IndexedDB:
 * the core's `capture_slice_jsonl` for the shot's span, written at the shot's
 * completion, under `filesDir/shot-captures/<shot id>.jsonl`. Its own
 * directory, so Erase all removes it whole ([erase]); the session recorder's
 * `captures/` is a different store.
 *
 * Writes are atomic (a temp file, then a rename), so a crash never leaves a
 * cut-off file the menu would offer as replayable. Writes, deletes and the
 * erase run one at a time ([lock]), so a write in flight can't put a file
 * back after Erase all. Device-local: never in backups (review-759).
 */
class ShotCaptureStore(private val dir: File) {
    constructor(context: Context) : this(File(context.filesDir, DIR))

    private val lock get() = LOCK

    private fun fileOf(id: String) = File(dir, "${safeName(id)}.jsonl")

    /** Write [id]'s capture. Nothing for an empty slice. Throws on a failed write. */
    fun write(id: String, jsonl: String) {
        if (jsonl.isBlank()) return
        synchronized(lock) { SafeFile.writeBytes(fileOf(id), jsonl.toByteArray(Charsets.UTF_8), keepBackup = false) }
    }

    /** [id]'s capture, or null when it has none. */
    fun read(id: String): String? = synchronized(lock) { fileOf(id).takeIf { it.isFile }?.readText() }

    /** Whether [id] has a capture. */
    fun has(id: String): Boolean = fileOf(id).isFile

    /** The shot ids with a capture. */
    fun ids(): Set<String> = synchronized(lock) {
        dir.listFiles { f -> f.isFile && f.name.endsWith(FILE_EXT) }.orEmpty()
            .map { unsafeName(it.name.removeSuffix(FILE_EXT)) }.toSet()
    }

    /** Drop the captures of [ids] (rows that left the history, or past the limit). */
    fun delete(ids: Collection<String>) {
        if (ids.isEmpty()) return
        synchronized(lock) { for (id in ids) fileOf(id).delete() }
    }

    /** Erase all: every file under the directory, then the directory. The number removed. */
    fun erase(): Int = synchronized(lock) {
        val files = dir.walkBottomUp().filter { it.isFile }.toList()
        files.forEach { it.delete() }
        dir.deleteRecursively()
        files.size
    }

    companion object {
        /** One lock for the directory, whichever instance holds it (the
         *  history's delete hook and the library's writes and erase). */
        private val LOCK = Any()
        const val DIR = "shot-captures"
        private const val FILE_EXT = ".jsonl"

        /** A shot id as a file name: `:` and `/` are escaped, reversibly. */
        internal fun safeName(id: String): String = id.replace("%", "%25").replace(":", "%3A").replace("/", "%2F")
        internal fun unsafeName(name: String): String = name.replace("%2F", "/").replace("%3A", ":").replace("%25", "%")
    }
}
