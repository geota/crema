package coffee.crema.history

import coffee.crema.core.HistoryLateImport
import coffee.crema.core.HistoryRowIn
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import java.io.File
import kotlin.concurrent.withLock

/*
 * #310 A5: late rows after the flip (SQLite SPEC §11 steps 8 and 9, S13, N9).
 *
 * An older build (a rollback, a hotfix from old code) keeps writing the P3
 * stores: `shots.db`, P3a's `history-pending.jsonl`, and before P3a
 * `shots.json`. Each boot on stage 2:
 *
 * - **The prefilter (N9).** The sizes and mtimes of `shots.db`, its `-wal`,
 *   P3a's journal and `shots.json` against those recorded when the ids were
 *   last read. Unchanged: nothing is read.
 * - **Step 8.** Otherwise every id in `shots.db` is read, read-only (S12),
 *   never `MAX(rowid)`: an older build that deletes the newest row and
 *   records one keeps the count and the max. Rows whose ids
 *   `migration_source` doesn't hold go into `history.db` with their heavy
 *   parts, insert-if-absent, a pulled Visualizer duplicate skipped (N8),
 *   their ids into `migration_source` in the same transaction. So a row
 *   deleted in `history.db` doesn't come back, and a row an older build
 *   deleted comes back from `history.db` as it was, its curve maybe gone
 *   with its details ("curve missing", never a manual log). The same rule
 *   reads P3a's journal (never written after the flip) and `shots.json`'s
 *   rows since P3a's own baseline (S13). The baseline moves to the stamps
 *   read before the ids, so a write during the read is read next time.
 * - **Step 9.** A row that came with no series (`late_ids`): an older build
 *   writes the series after the row. Each boot, one that has landed goes
 *   into its row.
 * - Every row comes in the core's shape (#1262): the shot whole, its curve,
 *   profile and brew series in the row.
 *
 * A failure reads as "can't tell now": the baseline stays, and the next
 * boot reads again. Nothing here writes or deletes a P3 file.
 */
internal class HistoryLate(
    private val filesDir: File,
    private val shotsDb: File,
    private val tables: HistoryTables,
    private val series: SeriesFiles,
    private val json: Json,
) {
    /** What one run did, for diagnostics and tests. */
    data class Report(val read: Boolean, val imported: List<String>, val filled: List<String>)

    private val shotsJson get() = File(filesDir, HistoryStore.FILE_NAME)
    private val p3Journal get() = File(filesDir, HistoryStore.PENDING_NAME)

    /** Steps 8 and 9 into [a]. [force]: read the ids whatever the prefilter says (the flip's own boot, M9). */
    fun run(a: HistoryAuthority, force: Boolean = false): Report {
        val db = a.db
        val baseline = db.now { it.lateBaseline() }?.let { runCatching { json.decodeFromString(LateBaseline.serializer(), it) }.getOrNull() } ?: LateBaseline()
        // Read before the ids: a write after this moves them again.
        val stamps = LateBaseline.now(filesDir, shotsDb, baseline.shotsJsonHash)
        val imported = ArrayList<String>()
        var read = false
        if (force || baseline.movedFrom(stamps) || TEST_ALWAYS_READ) {
            read = true
            val late = ArrayList<String>()
            val fromShotsDb = HashSet<String>()
            fun import(rows: List<Pair<String, HistoryRowIn>>) {
                for (chunk in rows.chunked(BATCH)) {
                    // Under the source's lock, as every writer of history.db (REVIEW-466 note 3).
                    val out = a.source.lock.withLock { db.now { it.importLate(HistoryLateImport(chunk.map { r -> r.second }, chunk.map { r -> r.first }, null, null)) } }
                    a.send(out.written.change)
                    val skipped = out.present.toSet() + out.written.duplicates.map { it.id }
                    imported += chunk.map { it.first }.filterNot { it in skipped }
                }
            }
            // shots.db, read-only (S12). An open or read that fails throws: the baseline stays.
            ReadOnlyShots.open(shotsDb)?.use { ro ->
                val fresh = db.now { it.notInMigrationSource(ro.ids().sorted()) }
                val rows = ro.rows(fresh)
                val ins = rows.mapNotNull { (id, r) ->
                    val (rowJson, heavy) = r
                    if (zeroSamples(rowJson)) late += id
                    // In the core's shape (#1262): the row, its heavy parts and the curve its series file has now.
                    val shot = runCatching { tables.decodeRow(rowJson).shot }.getOrNull() ?: return@mapNotNull null
                    val samples = (series.read(id) as? SeriesRead.Found)?.samples.orEmpty()
                    coreIn(shot.copy(samples = samples, profile = tables.decodeProfile(heavy.profileJson), brewSeries = tables.decodeBrewSeries(heavy.brewSeriesJson)))?.let { id to it }
                }
                import(ins)
                fromShotsDb += imported
            }
            // P3a's journal, by the same id rule, never written here. Its last action per id wins,
            // as P3a's own merge applies them in order: the last put, and none after a delete
            // (REVIEW-475 N1). A put for an id this run just brought from shots.db is the newer
            // version (an older build's edit it couldn't write there): it replaces it.
            val entries = journalLast()
            if (entries.isNotEmpty()) {
                val fresh = db.now { it.notInMigrationSource(entries.map { e -> e.id }) }.toHashSet()
                fun rowIn(shot: StoredShot): HistoryRowIn? {
                    val samples = (series.read(shot.id) as? SeriesRead.Found)?.samples
                    if (samples == null && shot.brewMethod == null) late += shot.id
                    return coreIn(shot.copy(samples = samples.orEmpty()))
                }
                import(entries.filter { it.id in fresh }.mapNotNull { e -> rowIn(e)?.let { e.id to it } })
                val again = entries.filter { it.id in fromShotsDb }.mapNotNull { rowIn(it)?.copy(pulled = false) }
                if (again.isNotEmpty()) a.send(a.source.lock.withLock { db.now { it.upsert(again) } }.change)
            }
            // shots.json's rows since P3a's own baseline (S13): only when its bytes moved.
            var hash = baseline.shotsJsonHash
            var incomplete = false
            if (stamps.shotsJson != baseline.shotsJson || force) {
                val bytes = shotsJson.takeIf { it.exists() }?.readBytes()
                val now = bytes?.let(LateBaseline::sha256)
                if (bytes != null && now != baseline.shotsJsonHash) {
                    val blob = runCatching { json.decodeFromString(ListSerializer(StoredShot.serializer()), bytes.toString(Charsets.UTF_8)) }.getOrNull()
                    if (blob != null) {
                        val fresh = db.now { it.notInMigrationSource(blob.map { s -> s.id }) }.toHashSet()
                        val ins = ArrayList<Pair<String, HistoryRowIn>>()
                        for (row in blob.filter { it.id in fresh }.distinctBy { it.id }) {
                            val samples = row.samples.ifEmpty {
                                when (val r = series.read(row.id)) {
                                    is SeriesRead.Found -> r.samples
                                    is SeriesRead.Unavailable -> { incomplete = true; continue }
                                    else -> emptyList()
                                }
                            }
                            // The curve in the row (#1262): an old build's prune of the .json can't take it.
                            if (samples.isEmpty() && row.brewMethod == null) late += row.id
                            val rowIn = coreIn(row.copy(samples = samples))
                            if (rowIn == null) { incomplete = true; continue }
                            ins += row.id to rowIn
                        }
                        import(ins)
                    }
                    if (!incomplete) hash = now
                }
            }
            val lateIds = (db.now { it.lateIds() } + late).distinct()
            // The stamps as the read left them: a read-only open of a WAL file can make its -wal and
            // -shm. Nothing writes the P3 files between the read and here: this runs inside the store's
            // open, under `HistoryStore.lock`; on stage 2 no store in this process writes shots.db
            // (`STAGE2_IN_PROCESS` turns a stale one to the journal); and an older build can't run
            // beside us. If any of that changes, take the stamps before the read (REVIEW-475 N5).
            val after = LateBaseline.now(filesDir, shotsDb, baseline.shotsJsonHash)
            // A shots.json row that couldn't come in now is looked at again next boot.
            val next = after.copy(shotsJsonHash = hash, shotsJson = if (incomplete) null else stamps.shotsJson)
            a.source.lock.withLock { db.now { it.importLate(HistoryLateImport(emptyList(), emptyList(), lateIds, json.encodeToString(LateBaseline.serializer(), next))) } }
        }
        return Report(read, imported, fillLate(a))
    }

    /** Step 9: each late row whose series has landed gets it, and its summary. */
    private fun fillLate(a: HistoryAuthority): List<String> {
        val ids = a.db.now { it.lateIds() }
        if (ids.isEmpty()) return emptyList()
        val still = ArrayList<String>()
        val filled = ArrayList<String>()
        val rows = a.db.now { it.get(ids) }.associateBy { it.id }
        for (id in ids) {
            val row = rows[id]?.let { runCatching { tables.decodeRow(it.rowJson) }.getOrNull() } ?: continue
            val read = series.read(id)
            if (read is SeriesRead.Found) {
                // Into the row, in the core's shape (#1262).
                a.write(listOf(HistoryAuthority.Write(row.shot.copy(samples = read.samples))))
                filled += id
            } else {
                still += id
            }
        }
        a.source.lock.withLock { a.db.now { it.importLate(HistoryLateImport(emptyList(), emptyList(), still, null)) } }
        return filled
    }

    /** [shot], whole, as a new row in the core's shape (#1262), or null (named in the log) when it can't be one. */
    private fun coreIn(shot: StoredShot): HistoryRowIn? = runCatching {
        HistoryRowIn(coreRow(tables, null, shot).raw, null, pulled = true)
    }.onFailure { runCatching { coffee.crema.diag.DiagLog.add("history: late row ${shot.id} not imported: ${it.message}") } }.getOrNull()

    private fun zeroSamples(rowJson: String): Boolean = runCatching {
        val r = tables.decodeRow(rowJson)
        r.summary?.sampleCount == 0u && r.shot.brewMethod == null
    }.getOrDefault(false)

    /** P3a's journal's last put per id, in the order of each id's last line; an id whose last line is a delete has none. */
    private fun journalLast(): List<StoredShot> {
        if (!p3Journal.exists()) return emptyList()
        val last = LinkedHashMap<String, JournalEntry>()
        for (line in p3Journal.readLines()) {
            if (line.isBlank()) continue
            val e = runCatching { json.decodeFromString(JournalEntry.serializer(), line) }.getOrNull() ?: continue
            val id = e.id ?: continue
            last.remove(id)
            last[id] = e
        }
        return last.values.mapNotNull { e ->
            e.put?.let { p -> if (p.profile == null && e.fillProfile != null) p.copy(profile = e.fillProfile) else p }
        }
    }

    companion object {
        /** Rows per import transaction. */
        const val BATCH = 250

        /** Test seam: the prefilter always says "moved" (its own test turns it off). */
        @androidx.annotation.VisibleForTesting
        @Volatile internal var TEST_ALWAYS_READ = false
    }
}
