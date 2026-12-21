package coffee.crema.history

import coffee.crema.core.HistoryDbException
import coffee.crema.core.HistoryFtsCheck
import coffee.crema.core.HistoryJournalMode
import coffee.crema.core.HistoryRole
import coffee.crema.core.HistoryRowIn
import coffee.crema.ui.TelemetrySample
import coffee.crema.visualizer.wireSample
import coffee.crema.visualizer.wireShotJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import java.io.File
import java.util.Collections

/*
 * #1262 point 5, #1086 item 1: the row upgrade. Stage 2's truth file holds
 * this app's own flat rows: a row's JSON without its curve, its profile and
 * brew series in `shot_heavy`, its curve in `shot-series/`. The upgrade
 * rewrites every such row in the core's shape, the one the core writes and a
 * backup carries (`wireShotJson(forBackup = true)`): the curve, profile and
 * brew series in the row. It runs once, at open, before the store's rows
 * reach anyone, and only with nothing waiting to be saved. Until it
 * ends the store is blocked, so a write goes to stage 2's journal.
 *
 * As the flip did, it keeps the old data as a copy:
 * 1. The truth file, generation n, is copied into generation n+1 (or the
 *    next one whose file isn't a finished copy), marked `upgrading`, which
 *    no build reads as the truth.
 * 2. Each flat row of the copy is rewritten in the core's shape, a batch per
 *    transaction, and its `shot_heavy` row removed. A row the core already
 *    wrote stays byte for byte. As a backup's restore does, a curve file
 *    that doesn't decode and a profile the core can't read are left out of
 *    the row (each named in the log); the old copy keeps them.
 * 3. Verify, against generation n and `shot-series/`: the ids both ways;
 *    each core row as n holds it; each rewritten row decodes to n's shot,
 *    its curve the series file's sample for sample, its profile and brew
 *    series n's `shot_heavy`'s; no `shot_heavy` left; the derived columns,
 *    `integrity_check` and the search index's check; and n not written
 *    since the copy.
 * 4. The switch, in one hold of the store's lock: stage 2's journal (the
 *    writes made during steps 1 to 3) lands in n through the flat writer it
 *    was written for; the rows it wrote are brought into the copy in the
 *    core's shape and checked as in step 3; then `done` with
 *    `row_shape = core` in the file, the done-record, the marker, each
 *    naming n+1, and the store attaches it. A flat journal line never meets
 *    a core row. Fail: the copy is deleted at once, the store goes on with
 *    n, and a later boot tries again (after running short of space, only
 *    once there is more).
 *
 * Generation n and `shot-series/` are not written by steps 1 to 3, and n
 * only by the journal at the switch: they are the old copy.
 * A kill anywhere leaves n the truth (the marker names it until the end) or
 * n+1 finished, and nothing lost either way.
 */

/** Where a test stops the upgrade, as a kill would, or makes one of its checks fail (each verify check has one). */
@androidx.annotation.VisibleForTesting
enum class UpgradeFault {
    // Kills: the process dies here.
    AFTER_COPY, IN_CONVERT, AFTER_CONVERT, IN_VERIFY, AFTER_DONE, AFTER_DONE_RECORD, AFTER_MARKER,

    // Verify mutations: each must fail its own check.
    DROP_ROW, EXTRA_ROW, SKIP_ROW, ALTER_CORE_ROW, ALTER_SHOT, DROP_SAMPLE, ALTER_PROFILE, ALTER_BREW, HEAVY_LEFT,
    UNREADABLE, DERIVED, INTEGRITY, FTS_NOT_READY, SOURCE_WRITTEN,
}

/** What the upgrade did. */
internal sealed interface UpgradeOutcome {
    /**
     * Passed: [db] is the truth, open, generation [generation]. [curveless]:
     * rows whose curve file was there and wouldn't read, so went without one;
     * [profileless]: rows whose profile the core can't read, left out as a
     * backup's restore leaves it. The old copy keeps both.
     */
    class Done(val generation: Int, val db: HistoryDbBridge, val rewritten: Int, val curveless: List<String>, val profileless: List<String>) : UpgradeOutcome

    /** Didn't pass: generation n stays the truth. [needBytes]: ran short of space, and needs this much free before it tries again; else 0. */
    data class Failed(val why: String, val needBytes: Long = 0) : UpgradeOutcome
}

internal class HistoryRowUpgrade(
    /** The truth file, generation [fromGeneration], open and not yet the store's. */
    private val from: HistoryDbBridge,
    private val fromGeneration: Int,
    private val files: Stage2Files,
    private val tables: HistoryTables,
    private val series: SeriesFiles,
    private val freeSpace: () -> Long,
    private val now: () -> Long = System::currentTimeMillis,
) {
    /** The generation whose file says `done`, once it does: from then on it is the truth, whatever fails after. */
    @Volatile var doneGeneration: Int? = null
        private set

    private class Failure(why: String, val needBytes: Long = 0) : Exception(why)

    private fun fail(why: String, needBytes: Long = 0): Nothing = throw Failure(why, needBytes)

    /** The copy this try made, until it says done: deleted when the try fails, so a failed try leaves no file behind. */
    private var made: java.io.File? = null

    /** What this try's space check asked for, and the free space it found. */
    private var need = 0L
    private var freeAtStart = 0L

    /** A row the upgrade rewrote: the curve its series file held, and whether its profile, which the core can't read, was left out. */
    private class Rewritten(val samples: List<TelemetrySample>, val profileLeft: Boolean)

    /** What step 2 did: the rows it rewrote, and those that went without a part the old copy keeps. */
    private class Rewrite(val rows: Map<String, Rewritten>, val curveless: List<String>, val profileless: List<String>)

    /** What [prepare] left for [finish]: the copy, open, rewritten and verified, not yet done. */
    private var copy: HistoryDbBridge? = null
    private var generation = 0
    private var rewrite: Rewrite? = null

    /**
     * Steps 1 to 3, outside the store's lock: the copy, its rows rewritten,
     * verified. Null when it passed and [finish] may switch; else why not
     * (the copy deleted already).
     */
    fun prepare(): UpgradeOutcome.Failed? = guard { prepareOrFail(); null } as UpgradeOutcome.Failed?

    /**
     * Step 4, under the store's lock, which the store holds from before it
     * drained stage 2's journal into generation n until it attaches the
     * truth: the rows that drain wrote ([late], by id) brought into the copy
     * in the core's shape and checked, then `done`, the done-record and the
     * marker. A flat journal line never meets a core row.
     */
    fun finish(late: Collection<String>): UpgradeOutcome = checkNotNull(guard { finishOrFail(late) })

    /** The try ends without a switch: [why] it couldn't, the copy deleted. */
    fun abandon(why: String): UpgradeOutcome.Failed {
        runCatching { copy?.now { it.closeAll() } }
        copy = null
        dropCopy()
        return UpgradeOutcome.Failed(why)
    }

    private inline fun guard(block: () -> UpgradeOutcome?): UpgradeOutcome? = try {
        block()
    } catch (e: SimulatedCrash) {
        // A kill (tests): the process's files close with it, the copy's included.
        runCatching { copy?.now { it.closeAll() } }
        copy = null
        throw e
    } catch (e: Failure) {
        closeCopy()
        dropCopy()
        UpgradeOutcome.Failed(e.message ?: "the row upgrade failed", e.needBytes)
    } catch (e: Throwable) {
        closeCopy()
        dropCopy()
        // Out of space part-way, though the check passed: not again until there's more than there was.
        val short = SpaceReserve.isOutOfSpace(e)
        UpgradeOutcome.Failed("${e.javaClass.simpleName}: ${e.message}", if (short) maxOf(need, freeAtStart + MARGIN_BYTES) else 0)
    }

    private fun closeCopy() {
        if (doneGeneration != null) return
        runCatching { copy?.now { it.closeAll() } }
        copy = null
    }

    /** A try that failed before its copy said done: the copy and its sidecars deleted at once, for the space they hold. Never the truth. */
    private fun dropCopy() {
        if (doneGeneration != null) return
        val f = made ?: return
        deleteFile(f)
    }

    private fun prepareOrFail() {
        need = spaceNeeded()
        freeAtStart = freeSpace()
        if (freeAtStart < need) fail("Not enough free space to update the shot history ($need bytes needed, $freeAtStart free)", need)
        generation = target()
        val file = files.db(generation)
        val sourceSeq = from.now { it.writeSeq() }
        made = file
        from.now { it.upgradeCopyTo(file.path, HistoryJournalMode.WAL, generation.toUInt()) }
        crash(UpgradeFault.AFTER_COPY)
        duringForTest?.invoke()
        val c = try {
            HistoryDbBridge.openNow(file, HistoryDbBridge.options(HistoryRole.AUTHORITY))
        } catch (e: HistoryDbException) {
            fail("the copy didn't open: ${e.javaClass.simpleName}: ${e.message}")
        }
        copy = c
        val sourceIds = idsOf(from)
        val r = rewrite(c, sourceIds)
        crash(UpgradeFault.AFTER_CONVERT)
        verify(c, sourceIds, r.rows, sourceSeq)?.let { fail("Verify failed: $it") }
        rewrite = r
    }

    private fun finishOrFail(late: Collection<String>): UpgradeOutcome {
        val c = copy ?: fail("the copy isn't ready")
        val r = rewrite ?: fail("the copy isn't ready")
        val caught = if (late.isEmpty()) Rewrite(emptyMap(), emptyList(), emptyList()) else catchUp(c, late.toSortedSet())
        c.now { it.setMigrationDone(now()) }
        doneGeneration = generation
        crash(UpgradeFault.AFTER_DONE)
        files.writeDone(generation, now())
        crash(UpgradeFault.AFTER_DONE_RECORD)
        files.writeMarker(Stage2Marker(STAGE2_DONE, generation = generation, atMs = now()))
        crash(UpgradeFault.AFTER_MARKER)
        copy = null
        return UpgradeOutcome.Done(generation, c, r.rows.size + caught.rows.size, r.curveless + caught.curveless, r.profileless + caught.profileless)
    }

    /**
     * The rows [ids] that stage 2's journal wrote into generation n after the
     * copy, into the copy as n holds them now: each in the core's shape (a
     * row the core wrote as it is), one n no longer holds removed; then each
     * checked as step 3 checks a row.
     */
    private fun catchUp(c: HistoryDbBridge, ids: Set<String>): Rewrite {
        val out = HashMap<String, Rewritten>()
        val curveless = ArrayList<String>()
        val profileless = ArrayList<String>()
        for (chunk in ids.toList().chunked(batch)) {
            val theirs = from.now { it.get(chunk) }.associate { it.id to it.rowJson }
            val gone = chunk.filter { it !in theirs }
            if (gone.isNotEmpty()) c.now { it.delete(gone) }
            val flat = theirs.filterValues { !isNativeRow(it) }.keys.toList()
            val heavy = if (flat.isEmpty()) emptyMap() else from.now { it.heavy(flat) }.associateBy { it.id }
            val rows = theirs.map { (id, raw) ->
                if (!isNativeRow(raw)) {
                    val (row, rewritten) = convert(id, raw, heavy[id], curveless, profileless)
                    out[id] = rewritten
                    row
                } else {
                    raw
                }
            }
            if (rows.isNotEmpty()) c.now { it.upsert(rows.map { HistoryRowIn(rowJson = it, heavy = null, pulled = false) }) }
            val mine = c.now { it.get(chunk) }.associate { it.id to it.rowJson }
            for (id in gone) if (id in mine) fail("Verify failed: row $id is still in the copy after its delete")
            c.now { it.heavy(chunk) }.firstOrNull { it.id in out }?.let { fail("Verify failed: row ${it.id} kept its heavy parts outside the row") }
            for ((id, source) in theirs) {
                val stored = mine[id] ?: fail("Verify failed: row $id didn't land in the copy")
                val r = out[id]
                if (r == null) {
                    if (stored != source) fail("Verify failed: row $id differs from the truth file's")
                } else {
                    checkRewritten(id, stored, source, heavy[id], r)?.let { fail("Verify failed: $it") }
                }
            }
        }
        return Rewrite(out, curveless, profileless)
    }

    /**
     * Free space the upgrade needs: the copy (the truth file again); each
     * curve in its row, uncompressed and in the core's longer JSON (twice its
     * series' JSON); the WAL and the pages a rewritten row frees before they
     * are reused (the truth file again); and a margin.
     */
    private fun spaceNeeded(): Long {
        val db = from.now { it.sizeBytes() }.toLong()
        val rows = db * 2 + curveBytes() * 2
        return rows + maxOf(MARGIN_BYTES, rows / 10)
    }

    /** The curves' JSON, uncompressed: a `.series.gz` says its size in its last four bytes (mod 4 GiB), a `.json` is it. */
    private fun curveBytes(): Long = series.dir.listFiles()?.sumOf { f ->
        when {
            f.name.endsWith(SeriesFiles.GZ) -> gzipSize(f) ?: (f.length() * 10)
            f.name.endsWith(".json") -> f.length()
            else -> 0L
        }
    } ?: 0L

    private fun gzipSize(f: java.io.File): Long? = runCatching {
        java.io.RandomAccessFile(f, "r").use { r ->
            if (r.length() < 18) return@use null
            r.seek(r.length() - 4)
            val b = ByteArray(4).also { r.readFully(it) }
            (b[0].toLong() and 0xff) or ((b[1].toLong() and 0xff) shl 8) or ((b[2].toLong() and 0xff) shl 16) or ((b[3].toLong() and 0xff) shl 24)
        }
    }.getOrNull()

    /** The copy's generation: the first above n whose file is free or an earlier try's leftover. */
    private fun target(): Int {
        var g = fromGeneration + 1
        while (true) {
            when (files.probe(files.db(g))) {
                FileProbe.Absent, FileProbe.Leftover -> return g
                // A finished copy no record names, a newer build's, or one that won't open: left as it is.
                is FileProbe.Finished, is FileProbe.TooNew, is FileProbe.Unreadable -> g++
            }
        }
    }

    private fun idsOf(db: HistoryDbBridge): Set<String> {
        val out = HashSet<String>()
        var after = Long.MIN_VALUE
        while (true) {
            val page = db.now { it.idsCreatedBefore(ULong.MAX_VALUE, after, BATCH.toUInt()) }
            if (page.isEmpty()) break
            page.mapTo(out) { it.id }
            after = page.last().rid
            if (page.size < BATCH) break
        }
        return out
    }

    /**
     * Step 2: each flat row of [copy] in the core's shape, a batch per
     * transaction, its curve from `shot-series/` and its profile and brew
     * series from `shot_heavy`. A curve file that won't decode, or a profile
     * the core can't read, is left out (the old copy keeps it), as a
     * backup's restore does; a curve that can't be read now (an I/O error)
     * fails the try.
     */
    private fun rewrite(copy: HistoryDbBridge, ids: Set<String>): Rewrite {
        val out = HashMap<String, Rewritten>()
        val curveless = ArrayList<String>()
        val profileless = ArrayList<String>()
        var n = 0
        for (chunk in ids.sorted().chunked(batch)) {
            if (n++ > 0) crash(UpgradeFault.IN_CONVERT)
            val rows = copy.now { it.get(chunk) }.filterNot { isNativeRow(it.rowJson) }
            if (rows.isEmpty()) continue
            val heavy = copy.now { it.heavy(rows.map { r -> r.id }) }.associateBy { it.id }
            val sent = ArrayList<String>(rows.size)
            for (r in rows) {
                if (UpgradeFault.SKIP_ROW in FAULTS && out.isEmpty() && sent.isEmpty()) continue
                val (row, rewritten) = convert(r.id, r.rowJson, heavy[r.id], curveless, profileless)
                out[r.id] = rewritten
                sent += row
            }
            val missing = copy.now { it.upgradeRows(sent) }
            if (missing.isNotEmpty()) fail("${missing.size} rows left the copy while it was written")
        }
        return Rewrite(out, curveless, profileless)
    }

    /**
     * Flat row [id] ([rowJson], its `shot_heavy` parts [h], its curve from
     * `shot-series/`) in the core's shape. A curve file that won't decode goes
     * on [curveless], a profile the core can't read on [profileless], each
     * left out of the row; a curve that can't be read now fails the try.
     */
    private fun convert(id: String, rowJson: String, h: coffee.crema.core.HistoryHeavyRow?, curveless: MutableList<String>, profileless: MutableList<String>): Pair<String, Rewritten> {
        val samples = when (val s = series.peek(id)) {
            is SeriesRead.Found -> s.samples
            SeriesRead.Absent -> emptyList()
            SeriesRead.Corrupt -> emptyList<TelemetrySample>().also { curveless += id }
            is SeriesRead.Unavailable -> fail("the curve of $id couldn't be read: ${s.error}")
        }
        val whole = tables.decodeRow(rowJson).shot.copy(
            samples = samples,
            profile = tables.decodeProfile(h?.profileJson),
            brewSeries = tables.decodeBrewSeries(h?.brewSeriesJson),
        )
        var row = wireShotJson(whole, forBackup = true).toString()
        var profileLeft = false
        if (whole.profile != null && runCatching { tables.decodeRow(row) }.isFailure) {
            val bare = wireShotJson(whole.copy(profile = null), forBackup = true).toString()
            if (runCatching { tables.decodeRow(bare) }.isSuccess) {
                row = bare
                profileLeft = true
                profileless += id
            }
        }
        return row to Rewritten(samples, profileLeft)
    }

    /** Step 3. Null when it passes, else which check failed. */
    private fun verify(copy: HistoryDbBridge, sourceIds: Set<String>, rewritten: Map<String, Rewritten>, sourceSeq: ULong): String? {
        val copyIds = idsOf(copy).toMutableSet()
        if (UpgradeFault.DROP_ROW in FAULTS) copyIds.remove(copyIds.first())
        if (UpgradeFault.EXTRA_ROW in FAULTS) copyIds += "extra-row"
        if (copyIds != sourceIds) {
            return "ids: ${(sourceIds - copyIds).size} missing from the copy, ${(copyIds - sourceIds).size} not in the truth file"
        }
        var n = 0
        for (chunk in sourceIds.sorted().chunked(batch)) {
            if (n++ > 0) crash(UpgradeFault.IN_VERIFY)
            val theirs = from.now { it.get(chunk) }.associate { it.id to it.rowJson }
            val theirHeavy = from.now { it.heavy(chunk) }.associateBy { it.id }
            val mine = copy.now { it.get(chunk) }.associate { it.id to it.rowJson }
            val heavyLeft = copy.now { it.heavy(chunk) }.map { it.id }.toMutableList()
            if (UpgradeFault.HEAVY_LEFT in FAULTS && n == 1) heavyLeft += chunk.first()
            heavyLeft.firstOrNull { it in rewritten }?.let { return "row $it kept its heavy parts outside the row" }
            for (id in chunk) {
                val source = theirs[id] ?: return "row $id left the truth file"
                var stored = mine[id] ?: return "row $id left the copy"
                if (!isNativeRow(stored)) return "row $id is still a flat row"
                val r = rewritten[id]
                if (r == null) {
                    // A row the core wrote: copied as it was.
                    if (UpgradeFault.ALTER_CORE_ROW in FAULTS) stored += " "
                    if (stored != source) return "row $id differs from the truth file's"
                    continue
                }
                checkRewritten(id, stored, source, theirHeavy[id], r)?.let { return it }
            }
        }
        val stale = copy.now { it.derivedMismatches() }.let { if (UpgradeFault.DERIVED in FAULTS) it + "derived" else it }
        if (stale.isNotEmpty()) return "derived columns of ${stale.size} rows differ from their row_json"
        val problems = copy.now { it.integrityCheck() }.let { if (UpgradeFault.INTEGRITY in FAULTS) it + "page 1: damaged" else it }
        if (problems.isNotEmpty()) return "integrity_check: ${problems.take(3).joinToString("; ")}"
        val fts = if (UpgradeFault.FTS_NOT_READY in FAULTS) HistoryFtsCheck.NOT_READY else copy.now { it.ftsIntegrityCheck() }
        // Not checked is not passed (REVIEW-448 note 5).
        if (fts != HistoryFtsCheck.OK) return "the search index's check: $fts"
        // Nothing wrote the truth file since the copy: the copy holds all of it.
        val seq = from.now { it.writeSeq() } + if (UpgradeFault.SOURCE_WRITTEN in FAULTS) 1uL else 0uL
        if (seq != sourceSeq) return "the truth file was written during the upgrade (at $seq, copied at $sourceSeq)"
        return null
    }

    /** [stored], the copy's row for [id], against the truth file's flat row [source] and heavy parts [heavy], and the curve [r] read. */
    private fun checkRewritten(id: String, stored: String, source: String, heavy: coffee.crema.core.HistoryHeavyRow?, r: Rewritten): String? {
        val decoded = runCatching { tables.decodeRow(if (UpgradeFault.UNREADABLE in FAULTS) stored.replaceFirst("\"samples\":[", "\"samples\":[null,") else stored) }.getOrElse { return "row $id doesn't read back: ${it.message}" }
        var shot = decoded.shot
        if (UpgradeFault.ALTER_SHOT in FAULTS) shot = shot.copy(notes = "${shot.notes}!")
        if (UpgradeFault.DROP_SAMPLE in FAULTS && shot.samples.isNotEmpty()) shot = shot.copy(samples = shot.samples.drop(1))
        if (UpgradeFault.ALTER_PROFILE in FAULTS && shot.profile != null) shot = shot.copy(profile = JsonObject(emptyMap()))
        if (UpgradeFault.ALTER_BREW in FAULTS && shot.brewSeries != null) shot = shot.copy(brewSeries = shot.brewSeries?.copy(samples = emptyList()))
        val flat = tables.decodeRow(source).shot
        val profile = if (r.profileLeft) null else tables.decodeProfile(heavy?.profileJson)
        // As the core's shape holds a sample: a frame not known is 0, a channel at 0 is none.
        if (shot.samples != r.samples.map(::wireSample)) return "the curve of $id differs from its series file (${shot.samples.size} samples, ${r.samples.size} in the file)"
        if (shot.profile != profile) return "the profile of $id differs from the truth file's"
        if (shot.brewSeries != tables.decodeBrewSeries(heavy?.brewSeriesJson)) return "the brew series of $id differs from the truth file's"
        diff(bare(shot), bare(flat))?.let { return "row $id differs in $it" }
        return null
    }

    private fun bare(s: StoredShot) = s.copy(samples = emptyList(), profile = null, brewSeries = null)

    private fun crash(f: UpgradeFault) {
        if (FAULTS.remove(f)) throw SimulatedCrash("row upgrade ${f.name}")
    }

    companion object {
        /**
         * An earlier try's copy above generation [from] that a kill or a
         * force-stop left (not done: never the truth), deleted, so the space
         * it holds counts as free when the upgrade measures it. A finished
         * copy, a newer build's or one that won't open is left as it is.
         */
        fun dropLeftovers(files: Stage2Files, from: Int) {
            var g = from + 1
            while (true) {
                val f = files.db(g)
                when (files.probe(f)) {
                    FileProbe.Absent -> return
                    FileProbe.Leftover -> {
                        deleteFile(f)
                        return
                    }
                    is FileProbe.Finished, is FileProbe.TooNew, is FileProbe.Unreadable -> g++
                }
            }
        }

        private fun deleteFile(f: java.io.File) {
            for (suffix in listOf("", "-wal", "-shm", "-journal")) java.io.File(f.path + suffix).delete()
        }

        /** Free space kept beyond the estimate, at the least: the store and the app go on writing. */
        const val MARGIN_BYTES = 64L * 1024 * 1024

        /** Rows per batch: each carries its curve, so fewer than the flip's. */
        const val BATCH = 100

        /** [BATCH], or fewer for a test that stops between two. */
        @androidx.annotation.VisibleForTesting
        @Volatile internal var batch = BATCH

        /**
         * [s] without what the core's shape holds another way: the peaks,
         * which it works out from the curve (compared with the curve
         * instead), and a rating of 0, which it reads as unrated, as the
         * history does.
         */
        private fun normalised(s: StoredShot): StoredShot =
            s.copy(peakPressure = null, peakTemp = null, peakWeightG = null, rating = s.rating?.takeIf { it > 0 })

        /**
         * The first field [a] and [b] differ in, or null. An absent value, a
         * null and an empty list or object are one: the core's shape writes
         * some of them where the flat row left them out.
         */
        internal fun diff(a: StoredShot, b: StoredShot): String? {
            val x = normalised(a)
            val y = normalised(b)
            if (x == y) return null
            val ex = canonical(coffee.crema.ui.coreJson.encodeToJsonElement(StoredShot.serializer(), x)) as? JsonObject ?: JsonObject(emptyMap())
            val ey = canonical(coffee.crema.ui.coreJson.encodeToJsonElement(StoredShot.serializer(), y)) as? JsonObject ?: JsonObject(emptyMap())
            return (ex.keys + ey.keys).firstOrNull { ex[it] != ey[it] }
        }

        /** [e] without its nulls and empty lists and objects, at every depth; null when nothing is left. */
        private fun canonical(e: JsonElement): JsonElement? = when (e) {
            is JsonNull -> null
            is JsonObject -> e.mapNotNull { (k, v) -> canonical(v)?.let { k to it } }.takeIf { it.isNotEmpty() }?.let { JsonObject(it.toMap()) }
            is JsonArray -> e.takeIf { it.isNotEmpty() }?.let { a -> JsonArray(a.map { canonical(it) ?: JsonNull }) }
            else -> e
        }

        /**
         * Test seam: where the upgrade stops or fails. A kill fault fires once
         * (removed as it fires); a verify mutation holds until removed.
         */
        /** Test seam: runs once the copy is made, outside the store's lock, where a write can land. */
        @androidx.annotation.VisibleForTesting
        @Volatile internal var duringForTest: (() -> Unit)? = null

        @androidx.annotation.VisibleForTesting
        internal val FAULTS: MutableSet<UpgradeFault> = Collections.synchronizedSet(mutableSetOf())
    }
}
