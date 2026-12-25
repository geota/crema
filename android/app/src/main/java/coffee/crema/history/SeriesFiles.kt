package coffee.crema.history

import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.loadItem
import coffee.crema.ui.TelemetrySample
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong
import java.util.zip.GZIPInputStream
import java.util.zip.GZIPOutputStream

/*
 * One file per shot's telemetry (F10). From #310 P3a a new series is
 * `<name>.series.gz`, gzip JSON (SPEC §3). The `<name>.json` files a build
 * before it wrote stay where they are, read and never written or deleted: the
 * old copy. The suffix also keeps a new file out of an old build's prune, which
 * only deletes `.json`.
 */

/** What reading a shot's series found. */
internal sealed interface SeriesRead {
    data class Found(val samples: List<TelemetrySample>, val file: File) : SeriesRead
    data object Absent : SeriesRead
    /** A file is there and doesn't decode; it was kept aside. */
    data object Corrupt : SeriesRead
    /** A file is there and couldn't be read: an I/O error, which says nothing about it. */
    data class Unavailable(val error: String) : SeriesRead
}

internal class SeriesFiles(val dir: File, private val json: Json) {

    private val serializer = ListSerializer(TelemetrySample.serializer())

    /** Each shot's series writes, counted when one starts and again when it ends, so odd while one is under
     *  way. Kept for the store's life, an erase included: a number never comes back (#1015). */
    private val writes = ConcurrentHashMap<String, AtomicLong>()

    /** [id]'s count of series writes, to take before a read and give to [unwrittenSince] after it. */
    fun writeCount(id: String): Long = writes[id]?.get() ?: 0L

    /** Whether no write of [id]'s series was under way at [count], or has started since: only then does
     *  what a read found still describe the file. A row edit doesn't count. */
    fun unwrittenSince(id: String, count: Long): Boolean = count % 2 == 0L && writeCount(id) == count

    /** The new name: [HistoryStore.seriesFileName] with `.series.gz`. */
    fun gzFile(id: String): File = File(dir, HistoryStore.seriesFileName(id).removeSuffix(".json") + GZ)

    /** The F10 name, read but never written or deleted from P3a. */
    fun jsonFile(id: String): File = File(dir, HistoryStore.seriesFileName(id))

    /** The name before F10's encoding, read the same way. */
    fun legacyFile(id: String): File = File(dir, id.replace(Regex("[^A-Za-z0-9._-]"), "_") + ".json")

    /**
     * [id]'s series, in read order: `.series.gz`, then `.json`, then the
     * pre-rename name. A `.series.gz` that doesn't decode is kept aside and
     * the older files read in the same call: an intact `.json` the migration
     * copied it from is the curve (#1262 review).
     */
    fun read(id: String): SeriesRead {
        seriesReadsForTest.incrementAndGet()
        val gz = readGz(id)
        if (gz !is SeriesRead.Absent && gz !is SeriesRead.Corrupt) return gz
        val candidates = listOf(jsonFile(id), legacyFile(id)).distinctBy { it.name }
        for (f in candidates) {
            when (val outcome = loadItem(f, "shot telemetry", open = false) { json.decodeFromString(serializer, it) }) {
                is SafeLoad.Loaded -> return SeriesRead.Found(outcome.value, f)
                is SafeLoad.Corrupt -> return SeriesRead.Corrupt
                is SafeLoad.Unavailable -> return SeriesRead.Unavailable(outcome.error)
                SafeLoad.Absent -> Unit
            }
        }
        return gz
    }

    /**
     * [id]'s series as [read] finds it, with nothing moved, kept aside or
     * renamed whatever the outcome: the row upgrade (#1262) reads the old
     * copy and leaves `shot-series/` as it is.
     */
    fun peek(id: String): SeriesRead {
        val gz = peekGz(id)
        if (gz !is SeriesRead.Absent && gz !is SeriesRead.Corrupt) return gz
        // As [read]: a `.series.gz` that doesn't decode falls back to the older files.
        for (f in listOf(jsonFile(id), legacyFile(id)).distinctBy { it.name }) {
            when (val outcome = SafeFile.peek(f) { json.decodeFromString(serializer, it) }) {
                is SafeLoad.Loaded -> return SeriesRead.Found(outcome.value, f)
                is SafeLoad.Corrupt -> return SeriesRead.Corrupt
                is SafeLoad.Unavailable -> return SeriesRead.Unavailable(outcome.error)
                SafeLoad.Absent -> Unit
            }
        }
        return gz
    }

    private fun peekGz(id: String): SeriesRead {
        val gz = gzFile(id)
        return try {
            if (!gz.exists()) return SeriesRead.Absent
            val text = GZIPInputStream(gz.readBytes().inputStream()).use { it.readBytes() }.toString(Charsets.UTF_8)
            runCatching { SeriesRead.Found(json.decodeFromString(serializer, text), gz) }.getOrElse { SeriesRead.Corrupt }
        } catch (e: java.util.zip.ZipException) {
            SeriesRead.Corrupt
        } catch (e: java.io.EOFException) {
            SeriesRead.Corrupt
        } catch (e: java.io.IOException) {
            SeriesRead.Unavailable(e.message ?: "read failed")
        }
    }

    /** The size of [id]'s old-copy series file (`.json`, or the pre-rename name), 0 when there's none. */
    fun sourceLength(id: String): Long = maxOf(jsonFile(id).length(), legacyFile(id).length())

    /** Whether any file names [id]'s series. */
    fun exists(id: String): Boolean = gzFile(id).exists() || jsonFile(id).exists() || legacyFile(id).exists()

    private fun readGz(id: String): SeriesRead {
        val f = gzFile(id)
        while (true) {
            val count = writeCount(id)
            val bytes = try {
                if (!f.exists()) return SeriesRead.Absent
                f.readBytes()
            } catch (e: java.io.IOException) {
                return SeriesRead.Unavailable(e.message ?: "read failed")
            }
            try {
                val text = GZIPInputStream(bytes.inputStream()).use { it.readBytes() }.toString(Charsets.UTF_8)
                return SeriesRead.Found(json.decodeFromString(serializer, text), f)
            } catch (_: Exception) {
                beforeSetAside(id)
                // Under the write's lock, and only the file that was read: a write that landed since
                // put a good one there (#1015), which is read instead.
                synchronized(writes.computeIfAbsent(id) { AtomicLong() }) {
                    if (unwrittenSince(id, count)) {
                        // Kept aside, never deleted: the file may still be recovered by hand.
                        runCatching { f.renameTo(File(f.path + ".corrupt-" + System.currentTimeMillis())) }
                        return SeriesRead.Corrupt
                    }
                }
            }
        }
    }

    /** Write [samples] as [id]'s `.series.gz`, atomically. True when on disk. */
    fun write(id: String, samples: List<TelemetrySample>): Boolean = runCatching {
        dir.mkdirs()
        val raw = json.encodeToString(serializer, samples).toByteArray(Charsets.UTF_8)
        val out = ByteArrayOutputStream(raw.size / 4 + 64)
        GZIPOutputStream(out).use { it.write(raw) }
        beforeWrite(id)
        val count = writes.computeIfAbsent(id) { AtomicLong() }
        synchronized(count) {
            count.incrementAndGet()
            try {
                SafeFile.writeBytes(gzFile(id), out.toByteArray())
            } finally {
                count.incrementAndGet()
            }
        }
        true
    }.getOrDefault(false)

    /** Delete [id]'s `.series.gz`, the one file P3a writes. The `.json` files are the old copy. */
    fun deleteGz(id: String) {
        gzFile(id).delete()
    }

    /** Delete every file naming [id]'s series: the legacy backend, before any migration. */
    fun deleteAll(id: String) {
        for (f in listOf(gzFile(id), jsonFile(id), legacyFile(id))) f.delete()
    }

    companion object {
        const val GZ = ".series.gz"

        /** Test seam: runs before a series write, and may throw to fail it. */
        @androidx.annotation.VisibleForTesting
        @Volatile internal var beforeWrite: (String) -> Unit = {}

        /** Test seam: runs between a series that wouldn't decode and its setting aside, where a write can land. */
        @androidx.annotation.VisibleForTesting
        @Volatile internal var beforeSetAside: (String) -> Unit = {}
    }
}

/** Test seam: every series read, counted, so a test can say a load read none (#310 P4a). */
@androidx.annotation.VisibleForTesting
internal val seriesReadsForTest = java.util.concurrent.atomic.AtomicInteger()
