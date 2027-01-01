package coffee.crema.history

import coffee.crema.core.BrewSeries
import coffee.crema.core.HistoryChangeSet
import coffee.crema.core.HistoryLive
import coffee.crema.core.HistoryRole
import coffee.crema.core.HistoryRowIn
import coffee.crema.core.HistoryWritten
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.serialization.json.JsonObject
import java.io.File
import kotlin.concurrent.withLock

/*
 * #310 A5: `history.db` as the store's rows after the flip (SQLite SPEC §2,
 * §9, M10). [HistoryStore] keeps its memory as on `shots.db` and writes here
 * instead; History reads this file through [reads].
 *
 * - **Every write takes the source's lock** ([SqliteHistorySource.lock],
 *   REVIEW-466 note 3), inside `HistoryStore.lock`, so a walk's release of
 *   its held rows never interleaves with a write.
 * - **Every row in the core's shape** (#1262, X67), whole, its curve,
 *   profile and brew series in it ([write], [coreRowJson]): a part a write
 *   doesn't carry keeps the stored one (M10, the backfill rule), and a row
 *   stored already is patched field by field. Each row is checked before it
 *   goes and read back after.
 * - **Deletes** go through the source ([SqliteHistorySource.delete]): rows
 *   first, then their series, and while a walk is open a row of its set is
 *   held, its series kept until the walk ends (S6).
 * - Each write's change set goes out on [notices], in order (SPEC §10).
 */
internal class HistoryAuthority(
    val generation: Int,
    val db: HistoryDbBridge,
    val source: SqliteHistorySource,
    private val tables: HistoryTables,
    /** `shot-series/`: a row this file holds still in the flat shape has its curve there. */
    private val series: SeriesFiles,
    /** Takes the shots to match and the whole set of marked ids, each time they are read ([readMarks]). */
    private val onMarks: (Set<String>, Set<String>) -> Unit = { _, _ -> },
) {
    private var sent = 0L
    private val noticeFlow = MutableSharedFlow<IndexNotice>(extraBufferCapacity = 256, onBufferOverflow = BufferOverflow.DROP_OLDEST)

    /** Every write's change set, in order. */
    val notices: SharedFlow<IndexNotice> = noticeFlow.asSharedFlow()

    fun send(change: HistoryChangeSet?) {
        synchronized(noticeFlow) { noticeFlow.tryEmit(IndexNotice(++sent, change)) }
        if (change == null || change.kinds.marks) marksStale = true
        readMarks()
    }

    /** The shots to match are to be read: a read that fails is tried again at the next write. */
    @Volatile private var marksStale = true

    /** The shots to match (`Store::match_marks`) to [onMarks], if a write may have changed them since the last read. */
    fun readMarks() {
        if (!marksStale) return
        runCatching {
            source.lock.withLock {
                marksStale = false
                onMarks(db.now { it.matchMarks() }.toHashSet(), db.now { it.markedIds() }.toHashSet())
            }
        }.onFailure { marksStale = true }
    }

    /** Every row, by `rid`, light, as `shots.db` gave them; a row that won't decode is named in [unreadable]. */
    fun loadRows(unreadable: MutableList<String>): List<DbRow> {
        val out = ArrayList<DbRow>()
        var after = Long.MIN_VALUE
        while (true) {
            val page = db.now { it.idsCreatedBefore(ULong.MAX_VALUE, after, PAGE.toUInt()) }
            if (page.isEmpty()) break
            for (r in db.now { it.get(page.map { p -> p.id }) }) {
                val row = runCatching { tables.decodeRow(r.rowJson) }.getOrNull()
                if (row != null) {
                    out += if (row.native) row.copy(shot = row.shot.copy(samples = emptyList(), profile = null, brewSeries = null)) else row
                } else unreadable += r.id
            }
            after = page.last().rid
            if (page.size < PAGE) break
        }
        return out.sortedWith(compareByDescending<DbRow> { it.shot.completedAtMs }.thenByDescending { it.shot.id })
    }

    fun idsWithProfile(): Set<String> = db.now { it.idsWithProfile() }.toHashSet()

    /** The actual visible canonical row, if native; null for legacy side-series rows. */
    fun inline(id: String): DbRow? = db.now { it.get(listOf(id)) }.firstOrNull()?.let { r ->
        if (isNativeRow(r.rowJson)) tables.decodeRow(r.rowJson) else null
    }

    /** [id]'s profile and brew series as stored; both null when it has none. */
    fun heavy(id: String): Pair<JsonObject?, BrewSeries?> {
        val h = db.now { it.heavy(listOf(id)) }.firstOrNull() ?: return null to null
        return tables.decodeProfile(h.profileJson) to tables.decodeBrewSeries(h.brewSeriesJson)
    }

    /**
     * One shot to write: [shot] whole as far as the writer has it. Its empty
     * samples, null profile or null brew series keep the stored one (M10, the
     * backfill rule). [base]: the row to patch instead of the stored one (a
     * restore's own backup row). [fillProfile]: the profile when neither has
     * one. [whole]: the row replaces the stored one, its `bagDebit` too, and
     * moves no bag (a restore's).
     */
    class Write(val shot: StoredShot, val base: JsonObject? = null, val fillProfile: JsonObject? = null, val whole: Boolean = false)

    /** What a [write] landed: the core's answer, each row as stored now, and the rows whose profile the core can't read, so went without it. */
    class Written(val written: HistoryWritten, val rows: Map<String, DbRow>, val profileless: List<String>)

    /**
     * One write of [writes] in the core's shape, in one transaction (#1262).
     * Each row is checked by decoding it before it goes, and read back after.
     * Throws on failure: nothing of it landed, or (a read-back that differs)
     * what landed is named. Rows in [pulled] came from a Visualizer pull: a
     * new one whose Visualizer id another row holds isn't stored (N8), and
     * its id comes back. A row that takes from its bag ([DebitNow]) does so
     * in the same transaction (X70); what the store recorded for it is in the
     * rows that come back. All of [writes] are whole, or none is.
     */
    fun write(writes: List<Write>, pulled: Set<String> = emptySet()): Written = source.lock.withLock {
        val ids = writes.map { it.shot.id }
        val here = db.now { it.get(ids) }.associate { it.id to parseRow(it.rowJson) }
        val flat = here.filterValues { !isNativeRow(it) }.keys.toList()
        val flatHeavy = if (flat.isEmpty()) emptyMap() else db.now { it.heavy(flat) }.associateBy { it.id }
        val profileless = ArrayList<String>()
        val targets = LinkedHashMap<String, StoredShot>()
        val ins = writes.map { w ->
            val id = w.shot.id
            val stored = here[id]
            val before = stored?.let { storedWhole(tables, series, id, it, flatHeavy[id]) }
            // What the row takes goes with it, and is no part of the row.
            val target = keepingStored(w.shot, before, w.fillProfile).copy(debitNow = null)
            // A recipe shot takes only its annotations and sync ids (#1034), unless a restore writes the backup's row whole.
            if (w.base == null && before != null && isRecipeRun(before.run)) {
                recipeFactChange(before, target)?.let { throw CoreRowRefused("A recipe shot's recorded facts can't be edited: $it") }
            }
            // Nor does a restore's own row bring one: only this app says what takes.
            val base = w.base?.let { if (DebitNow.FIELD in it) JsonObject(it - DebitNow.FIELD) else it }
            val row = coreRow(tables, base ?: stored?.takeIf { isNativeRow(it) }, target)
            if (row.profileLeft) profileless += id
            targets[id] = row.target
            val take = w.shot.debitNow?.takeUnless { w.whole }
            val raw = if (take == null) row.raw else JsonObject(parseRow(row.raw) + (DebitNow.FIELD to take.toJson())).toString()
            HistoryRowIn(rowJson = raw, heavy = null, pulled = id in pulled)
        }
        val written = db.now { if (writes.any { w -> w.whole }) it.restoreBatch(ins) else it.upsert(ins) }
        // Only the store writes a row's `bagDebit`: where it isn't the one sent, it says so.
        val debits = written.bags.debits.associate { it.shotId to it.bagDebit }
        val dups = written.duplicates.mapTo(HashSet()) { it.id }
        afterUpsert(db, ids)
        // Read back: the row as stored now. The core may relink its run or keep a marked shot's pin, so those may move.
        val back = db.now { it.get(ids.filterNot { it in dups }) }.associate { it.id to it.rowJson }
        val rows = LinkedHashMap<String, DbRow>()
        for ((id, target) in targets) {
            if (id in dups) continue
            val raw = checkNotNull(back[id]) { "Shot $id didn't land" }
            val asked = if (id in debits) target.copy(bagDebitG = debits[id]) else target
            coreRowMismatch(tables, raw, asked, ignoreRun = true)?.let { error("Shot $id landed differently: $it") }
            rows[id] = tables.decodeRow(raw)
        }
        send(written.change)
        Written(written, rows, profileless)
    }

    /** The live libraries (SPEC §5, §6): derived data the coffee scope, effective tags and method labels read. */
    fun setLive(live: HistoryLive) {
        send(source.lock.withLock { db.now { it.setLive(live) } })
    }

    /** Remove [ids] (rule 1), through the source: rows, then their series (S6). On IO, under the store's lock. */
    fun deleteNow(ids: List<String>) {
        send(source.deleteNow(ids))
    }

    fun close() {
        release(db)
        runCatching { db.now { it.closeAll() } }
    }

    companion object {
        /** Rows per page of a load. */
        const val PAGE = 500

        /**
         * Every truth file open in this process, by path (S4: one connection
         * per file). A second store here (a view model made again while the
         * first one's store still holds the file) takes the file over: the
         * first one's bridge closes under the core's lock, so its later writes
         * fail into stage 2's journal rather than refusing the new store.
         */
        private val HELD = HashMap<String, HistoryDbBridge>()

        /** Test seam: runs between a [write]'s upsert and its read-back, with the file and the ids written; may change what landed, or throw. */
        @Volatile internal var afterUpsert: (HistoryDbBridge, List<String>) -> Unit = { _, _ -> }

        /** Opens [file] as the truth, taking it over from another store in this process. */
        fun openTakingOver(file: File): HistoryDbBridge = synchronized(HELD) {
            val key = file.absolutePath
            HELD.remove(key)?.let { old -> runCatching { old.now { it.closeAll() } } }
            HistoryDbBridge.openNow(file, HistoryDbBridge.options(HistoryRole.AUTHORITY)).also { HELD[key] = it }
        }

        /** [db], opened elsewhere (the flip's copy), is this process's holder of [file]. */
        fun hold(file: File, db: HistoryDbBridge) = synchronized(HELD) {
            val key = file.absolutePath
            HELD.remove(key)?.takeIf { it !== db }?.let { old -> runCatching { old.now { it.closeAll() } } }
            HELD[key] = db
        }

        private fun release(db: HistoryDbBridge) = synchronized(HELD) {
            HELD.entries.removeAll { it.value === db }
        }

        /** [db] is no longer this process's holder of its file: closed (the row upgrade's old copy, #1262). */
        fun closeHeld(db: HistoryDbBridge) {
            release(db)
            runCatching { db.now { it.closeAll() } }
        }

        /** Erase (S11): every truth file this process holds, closed under the core's lock, before anything goes. */
        fun closeEveryHeld() {
            val all = synchronized(HELD) { HELD.values.toList().also { HELD.clear() } }
            for (b in all) runCatching { b.now { it.closeAll() } }
        }
    }
}
