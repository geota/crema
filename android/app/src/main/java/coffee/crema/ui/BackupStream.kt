package coffee.crema.ui

import coffee.crema.core.BackupCounts
import coffee.crema.core.backupPrelude
import coffee.crema.core.backupShotLine
import coffee.crema.core.backupTail
import coffee.crema.history.ShotRow
import coffee.crema.history.ShotWalk
import coffee.crema.history.StoredShot
import coffee.crema.history.WalkRow
import coffee.crema.visualizer.wireShotJson
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.BufferedOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.util.zip.Deflater
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/*
 * The backup built one line at a time (#310 P2a, SPEC §7), the Android twin of
 * the web's `backup/stream.ts`. The core gives the lines: a prelude (header,
 * settings-like lines, roasters, beans), one line per shot and a tail
 * (methods, recipes, profiles). Joined, they're [backupBundleJsonl]'s bytes.
 * They go through a `ZipOutputStream` straight to a temporary file in the
 * cache directory, so a large history is never one string or one array.
 *
 * The header counts the shots first, so each shot is read twice: once to
 * learn whether the core can write it, once to write it. The shots come
 * through the history seam (#310 R1a): a [coffee.crema.history.ShotWalk]
 * whose rows and order are fixed when it opens, read twice in that order.
 * On P3a's store they're the snapshot's rows; on the SQLite store, its
 * export walk, which holds a delete until the walk ends (S6). Either way a
 * shot saved during the walk is in the next backup, and the same history
 * gives the same bytes.
 */

private const val MiB = 1024L * 1024

/** The same in both shells (SPEC §7): what an export refuses past, and a restore reads. */
internal object BackupLimits {
    /** One line of `backup.jsonl`. */
    const val MAX_LINE_BYTES = 16 * MiB
    /** `backup.jsonl` inflated: below zip64. */
    const val MAX_INFLATED_BYTES = 3 * 1024 * MiB
    /** The `.crema.zip` file. */
    const val MAX_FILE_BYTES = 2 * 1024 * MiB
}

/** The limits a walk checks; tests pass smaller ones. */
internal data class BackupWalkLimits(
    val maxLineBytes: Long = BackupLimits.MAX_LINE_BYTES,
    val maxInflatedBytes: Long = BackupLimits.MAX_INFLATED_BYTES,
    val maxFileBytes: Long = BackupLimits.MAX_FILE_BYTES,
)

/** Temporary backup files in the cache directory start with this. */
internal const val BACKUP_TEMP_PREFIX = "backup-tmp-"

/** The user cancelled: nothing was kept. */
internal class BackupCancelled : Exception("Backup cancelled.")

/** Past [BackupLimits]: refused, nothing kept. */
internal class BackupTooLarge(message: String) : Exception(message)

/** How far a walk is. */
data class BackupProgress(val shotsWritten: Int, val shotsTotal: Int)

/** The core's `BackupPrelude`. */
@Serializable
private data class Prelude(val jsonl: String, val omitted: List<OmittedBackupRow> = emptyList())

/** The core's `BackupShotLine`. */
@Serializable
private data class ShotLine(val line: String, val withoutProfile: Boolean = false, val hasCurve: Boolean = false)

/** What a walk built. */
internal class StreamedBackup(
    val file: File,
    val counts: BackupCounts,
    /** As [backupContentHash] would give for the same data. */
    val contentHash: String,
    val degraded: List<String>,
    /** Rows left out, of every kind, shots included. */
    val omitted: List<OmittedBackupRow>,
    /** Photos that couldn't be read, so went without: bean id and why. */
    val photosSkipped: List<String> = emptyList(),
    /** Every shot the walk held, in its order, the ones left out too (#310 R1a). */
    val shotIds: List<String> = emptyList(),
    /** Auto-backup's quick "changed?" mark, read before the walk began ([backupMark]); null when the store keeps no counter. */
    val mark: String? = null,
)

/** Which build a backup is: each has its own cancel and progress (#391 review). */
enum class BackupKind { FILE, DRIVE, DAILY }

/**
 * The running builds' cancels, one per kind: a cancel reaches only its own
 * build, and a build starting doesn't clear another's (#391 review).
 */
internal class BackupRuns {
    private val cancels = java.util.concurrent.ConcurrentHashMap<BackupKind, java.util.concurrent.atomic.AtomicBoolean>()

    /** A [kind] build starts: its own cancel. */
    fun start(kind: BackupKind): java.util.concurrent.atomic.AtomicBoolean =
        java.util.concurrent.atomic.AtomicBoolean().also { cancels[kind] = it }

    /** Cancel the [kind] build running now, if one is. */
    fun cancel(kind: BackupKind) {
        cancels[kind]?.set(true)
    }

    /** Whether any build is running now. */
    fun running(): Boolean = cancels.isNotEmpty()

    /** The build that started with [token] is over. */
    fun end(kind: BackupKind, token: java.util.concurrent.atomic.AtomicBoolean) {
        cancels.remove(kind, token)
    }
}

/**
 * Temporary backup files this process is still building, saving or
 * uploading, by path: the sweep leaves them, however old (#391 review). Added
 * by [backupTempFile], removed by [releaseBackupFile].
 */
private val liveBackupFiles: MutableSet<String> = java.util.concurrent.ConcurrentHashMap.newKeySet()

/** A temporary file for a backup, in [cacheDir], live until [releaseBackupFile]. */
internal fun backupTempFile(cacheDir: File, now: Long = System.currentTimeMillis()): File =
    File(cacheDir, "$BACKUP_TEMP_PREFIX$now-${(0..0xffffff).random().toString(16)}.zip")
        .also { liveBackupFiles += it.absolutePath }

/** Done with a backup's temporary file: remove it. */
internal fun releaseBackupFile(file: File) {
    file.delete()
    liveBackupFiles -= file.absolutePath
}

/**
 * Remove the temporary backup files in [cacheDir] older than [keepMs], and
 * not live in this process: at startup and before a backup.
 */
internal fun sweepBackupTemp(cacheDir: File, keepMs: Long = 10 * 60_000L, now: Long = System.currentTimeMillis()): Int {
    var removed = 0
    for (f in cacheDir.listFiles().orEmpty()) {
        if (!f.isFile || !f.name.startsWith(BACKUP_TEMP_PREFIX)) continue
        if (f.absolutePath in liveBackupFiles) continue
        val stamp = f.name.removePrefix(BACKUP_TEMP_PREFIX).substringBefore('-').toLongOrNull()
        if (stamp != null && now - stamp < keepMs) continue
        if (f.delete()) removed += 1
    }
    return removed
}

/** An output stream that counts what goes through, and refuses past [max]. */
private class CountingOut(private val out: OutputStream, private val max: Long) : OutputStream() {
    var count = 0L
        private set

    private fun add(n: Int) {
        count += n
        if (count > max) throw BackupTooLarge("The backup would pass ${max / MiB} MB.")
    }

    override fun write(b: Int) { add(1); out.write(b) }
    override fun write(b: ByteArray, off: Int, len: Int) { add(len); out.write(b, off, len) }
    override fun flush() = out.flush()
    override fun close() = out.close()
}

/**
 * Build the `.crema.zip` for [snap] into [out], one line at a time, with the
 * bean [photos] (bean id → file) sorted by id, and the shots of its history
 * source ([BackupSnapshot.history]). [stop] is checked between batches and
 * throws to stop: [BackupCancelled] for the user's cancel. On any throw [out]
 * is deleted, and the walk ends either way. [shotJson] is the shot's backup
 * JSON (a test can stand in for it).
 */
internal fun streamBackupZip(
    snap: BackupSnapshot,
    json: Json,
    createdAtMs: Long,
    appVersion: String,
    deviceLabel: String,
    photos: List<Pair<String, File>>,
    out: File,
    limits: BackupWalkLimits = BackupWalkLimits(),
    batch: Int = 25,
    stop: () -> Unit = {},
    onProgress: (BackupProgress) -> Unit = {},
    shotJson: (StoredShot) -> String = { wireShotJson(it, forBackup = true).toString() },
): StreamedBackup {
    try {
        val source = snap.history
        val envelope = backupEnvelope(snap, json)
        // Before the walk begins: a write during it moves the store past this mark.
        val mark = source.writeMark()?.let { backupMark(it, envelope.toString(), photos) }
        return source.openWalk().use { shots ->
            walk(shots, withBackupRuns(envelope, shots.exportRuns()), mark, json, createdAtMs, appVersion, deviceLabel, photos, out, limits, batch, stop, onProgress, shotJson)
        }
    } catch (t: Throwable) {
        releaseBackupFile(out)
        throw t
    }
}

private fun walk(
    shots: ShotWalk,
    envelope: String,
    mark: String?,
    json: Json,
    createdAtMs: Long,
    appVersion: String,
    deviceLabel: String,
    photos: List<Pair<String, File>>,
    out: File,
    limits: BackupWalkLimits,
    batch: Int,
    stop: () -> Unit,
    onProgress: (BackupProgress) -> Unit,
    shotJson: (StoredShot) -> String,
): StreamedBackup {
    val lineOf = { shot: WalkRow ->
        // Native rows carry complete telemetry from the frozen portable cut;
        // neither a later live detail read nor an Android projection is truth.
        val raw = shot.nativeRaw ?: shot.row?.let { row ->
            // A failed read stops the backup rather than leave a live row out.
            val whole = readWhole(shots::full, row)
            runCatching { shotJson(whole) }.getOrNull()
        }
        raw?.let { runCatching { json.decodeFromString(ShotLine.serializer(), backupShotLine(it)) }.getOrNull() }
    }
    stop()
    // Pass 1: which shots the core can write, so the header counts them.
    val ids = ArrayList<String>(shots.count)
    val readable = ArrayList<Boolean>(shots.count)
    val omitted = mutableListOf<OmittedBackupRow>()
    while (true) {
        val rows = shots.next(batch)
        if (rows.isEmpty()) break
        for (shot in rows) {
            val i = ids.size
            ids += shot.id
            readable += lineOf(shot) != null
            // By its place in the walk, as the whole-string path names it: [StreamedBackup.shotIds] holds the id.
            if (!readable[i]) omitted += OmittedBackupRow("shot", i, null)
        }
        stop()
    }
    val written = ids.size - omitted.size
    val marks = shots.exportMarks().let { m -> if (m.isEmpty()) m else m.filter(ids.filterIndexedTo(HashSet()) { i, _ -> readable[i] }::contains) }
    // As the whole-string export: shots of which none could be read are a
    // failed section, not a gap, or the file would look like a good backup of
    // nothing and retention would let it replace the copies that hold them.
    if (ids.isNotEmpty() && written == 0) error("none of the ${ids.size} shot rows could be read")
    val prelude = json.decodeFromString(
        Prelude.serializer(),
        backupPrelude(envelope, written.toUInt(), omitted.size.toUInt(), createdAtMs, appVersion, deviceLabel),
    )

    val hash = MessageDigest.getInstance("SHA-256")
    var inflated = 0L
    val degraded = mutableListOf<String>()
    val photosSkipped = mutableListOf<String>()
    var curves = 0u
    var shotsWritten = 0
    CountingOut(BufferedOutputStream(FileOutputStream(out), 64 * 1024), limits.maxFileBytes).use { counted ->
        ZipOutputStream(counted).use { zip ->
            zip.setLevel(Deflater.DEFAULT_COMPRESSION)
            // Entries carry the backup's own time, not the clock's, so the same
            // data gives the same zip (the cross-shell fixture is compared with it).
            zip.putNextEntry(ZipEntry(BACKUP_JSONL_ENTRY).apply { time = createdAtMs })
            var header = true
            /** Each line in the limit, counted, hashed after the header, and zipped. */
            fun push(text: String) {
                for (line in text.split('\n')) {
                    if (line.toByteArray(Charsets.UTF_8).size > limits.maxLineBytes) {
                        throw BackupTooLarge("A record is larger than ${limits.maxLineBytes / MiB} MB, which a backup can't hold.")
                    }
                }
                val bytes = text.toByteArray(Charsets.UTF_8)
                inflated += bytes.size
                if (inflated > limits.maxInflatedBytes) {
                    throw BackupTooLarge("The backup would pass ${limits.maxInflatedBytes / MiB} MB unzipped.")
                }
                if (header) {
                    // As backupContentHash: everything after the header line.
                    val nl = bytes.indexOf('\n'.code.toByte())
                    if (nl >= 0) hash.update(bytes, nl + 1, bytes.size - nl - 1)
                    header = false
                } else {
                    hash.update(bytes)
                }
                zip.write(bytes)
            }
            push(prelude.jsonl)
            // Pass 2: the same rows again, in the same order.
            shots.rewind()
            var i = 0
            while (true) {
                val rows = shots.next(batch)
                if (rows.isEmpty()) break
                for (shot in rows) {
                    check(i < ids.size && shot.id == ids[i]) { WALK_MOVED }
                    if (!readable[i++]) continue
                    val line = lineOf(shot) ?: error("A shot changed while it was being backed up. Try again.")
                    if (line.withoutProfile) degraded += shot.id
                    if (line.hasCurve) curves += 1u
                    push(line.line)
                    shotsWritten += 1
                    if (shotsWritten % batch == 0) {
                        onProgress(BackupProgress(shotsWritten, written))
                        stop()
                    }
                }
            }
            check(i == ids.size) { WALK_MOVED }
            push(backupTail(envelope, marks))
            zip.closeEntry()
            onProgress(BackupProgress(shotsWritten, written))
            for ((beanId, file) in photos.sortedBy { it.first }) {
                stop()
                val bytes = runCatching { file.readBytes() }
                    .onFailure { photosSkipped += "$beanId (${it.message})" }
                    .getOrNull() ?: continue
                hash.update(beanId.toByteArray(Charsets.UTF_8))
                hash.update(bytes)
                // Deflated: the web's streamed zips are too, and a stored entry
                // needs its size and CRC up front.
                zip.putNextEntry(ZipEntry("images/$beanId").apply { time = createdAtMs })
                zip.write(bytes)
                zip.closeEntry()
            }
        }
    }
    return StreamedBackup(
        file = out,
        counts = BackupCounts(shotsWritten.toUInt(), curves),
        contentHash = hash.digest().joinToString("") { "%02x".format(it) },
        degraded = degraded,
        omitted = prelude.omitted + omitted,
        photosSkipped = photosSkipped,
        shotIds = ids,
        mark = mark,
    )
}

/** A walk whose second read differs from its first: never written as a backup. */
private const val WALK_MOVED = "The shots changed while they were being backed up. Try again."

/**
 * Auto-backup's quick "changed?" mark (SQLite SPEC §9, #310 R1a): the
 * store's write mark with a hash of everything else a backup holds, the
 * envelope without its history and each photo's id, size and time. The same
 * mark means no history write and nothing else changed, so the walk and its
 * hash can be skipped. Whatever it can't see only builds a backup that the
 * content hash then finds unchanged.
 */
internal fun backupMark(writeMark: String, envelope: String, photos: List<Pair<String, File>>): String {
    val hash = MessageDigest.getInstance("SHA-256")
    hash.update(envelope.toByteArray(Charsets.UTF_8))
    for ((beanId, file) in photos.sortedBy { it.first }) {
        hash.update("\n$beanId:${file.length()}:${file.lastModified()}".toByteArray(Charsets.UTF_8))
    }
    return writeMark + "|" + hash.digest().joinToString("") { "%02x".format(it) }
}

/**
 * [shot] whole, from the store when it's light. A read that failed just now is
 * tried twice more; then the backup stops and says so, as it never reports
 * success for a backup that isn't complete (SPEC §7, #408 S5).
 */
internal fun readWhole(full: (ShotRow) -> StoredShot, shot: ShotRow): StoredShot {
    var last: coffee.crema.history.HistoryReadException? = null
    repeat(BACKUP_READ_TRIES) {
        try {
            return full(shot)
        } catch (e: coffee.crema.history.HistoryReadException) {
            last = e
        }
    }
    throw last ?: IllegalStateException("couldn't read shot ${shot.id}")
}

/** A row's read: once, and two retries. */
private const val BACKUP_READ_TRIES = 3

/** The member name of the lines inside a `.crema.zip`. */
internal const val BACKUP_JSONL_ENTRY = "backup.jsonl"

/**
 * Copy a built backup [file] into a picked document (#391 review). "wt"
 * first: a provider that doesn't truncate on "w" would leave an older, longer
 * backup's tail, and its central directory, behind. A provider that refuses
 * "wt" gets "w". Only a document this save opened can be half written, so
 * only that one is deleted on a failure: one it never opened is the user's,
 * untouched. True when the whole file was written.
 */
internal fun copyBackupToDocument(
    file: File,
    open: (mode: String) -> java.io.OutputStream?,
    delete: () -> Unit,
): Boolean {
    var opened = false
    val ok = runCatching {
        val out = runCatching { open("wt") }.getOrNull() ?: open("w")
        out?.use { stream ->
            opened = true
            file.inputStream().use { it.copyTo(stream) }
        } != null
    }.getOrDefault(false)
    if (!ok && opened) runCatching(delete)
    return ok
}
