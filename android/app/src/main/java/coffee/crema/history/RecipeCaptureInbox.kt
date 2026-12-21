package coffee.crema.history

import coffee.crema.core.ShotDisposition
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.file.Files
import java.nio.file.NoSuchFileException

/**
 * The durable completion inbox: every completion the native recipe FIFO
 * holds is stored here, one file per completion, before the core lets it go
 * (`recipeAckEntryJson`). Intake never waits on delivery, so a delivery
 * blocked on a failed cut cannot leave later completions only in memory.
 *
 * Lifecycle of one entry:
 * 1. Intake writes it in full and syncs it, then renames it into place; only
 *    then is the native head acknowledged. An entry is keyed by the head's
 *    native identity (the core entry's `id`), so storing a head the inbox
 *    already holds (a lost acknowledgement) is a no-op: it is acknowledged
 *    again, never stored twice. Delivery never takes an entry whose head the
 *    core still holds.
 * 2. Delivery takes the oldest entry only, builds what it writes once and
 *    records it in the entry ([update]: the commit, an unowned shot's row
 *    and debit, a set-aside's plain debits still to apply), writes and
 *    settles it, and only then removes it (X66). A kill resumes from what
 *    the entry records, never from something built again.
 *
 * Each entry carries its own completion's frozen context (fallback dose and
 * completion facts), never one resolved again at delivery. An entry the core
 * didn't queue (a commit a detach or Keep numbered for a write now, or an
 * older version's journal item) is kind `commit`, its commit recorded.
 */
internal class RecipeCaptureInbox(private val dir: File) {
    /** One stored completion: the core's entry and its frozen context. */
    class Entry(val id: String, val seq: Long, val raw: String) {
        private val envelope = Json.parseToJsonElement(raw).jsonObject
        /** The core's own entry JSON, exactly as `recipeHeadEntryJson` gave it. */
        val core: String = envelope.getValue("entry").jsonPrimitive.content
        private val coreJson = Json.parseToJsonElement(core).jsonObject

        init {
            check(coreJson.getValue("id").jsonPrimitive.content == id) { "Recipe inbox entry is filed under another id" }
        }
        val kind: String = coreJson.getValue("kind").jsonPrimitive.content
        val captureId: UInt? = (coreJson["captureId"] as? JsonPrimitive)?.longOrNull?.toUInt()
        val fallbackDoseG: Float? = (envelope["fallbackDoseG"] as? JsonPrimitive)?.floatOrNull
        /** What delivery has fixed so far, recorded with the entry ([update]). */
        val progress: JsonObject? = envelope["progress"] as? JsonObject
        val event: RecipeCompletionFacts? = (envelope["event"] as? JsonObject)?.let { e ->
            fun f(key: String) = (e[key] as? JsonPrimitive)?.floatOrNull
            RecipeCompletionFacts(
                durationMs = e.getValue("durationMs").jsonPrimitive.content.toLong(),
                yieldG = f("yieldG"),
                peakPressure = f("peakPressure"),
                peakTemp = f("peakTemp"),
                peakWeightG = f("peakWeightG"),
                disposition = ShotDisposition.valueOf(e.getValue("disposition").jsonPrimitive.content),
            )
        }

    }

    init {
        check(dir.isDirectory || dir.mkdirs()) { "Couldn't create the recipe capture inbox" }
    }

    /** [CAPACITY]; tests lower it to fill the inbox. */
    @Volatile internal var capacity = CAPACITY

    private fun fileOf(seq: Long, id: String, parent: File = dir) = File(parent, "%020d-%s.json".format(seq, id))
    private fun staged(file: File) = File(dir, "${file.name}.tmp")

    /**
     * Each entry's file, oldest first: one stored alone, or one of a pair
     * stored together in a `.pair` directory (#1047 R4: an unowned shot and
     * its checkpoint). A pair's directory is renamed into place whole, so a
     * kill keeps both or neither.
     */
    private fun entryFiles(): List<File> = (dir.listFiles() ?: throw IOException("Couldn't list the recipe capture inbox"))
        .flatMap { f ->
            when {
                f.name.endsWith(".json") -> listOf(f)
                f.name.endsWith(PAIR) && f.isDirectory ->
                    (f.listFiles() ?: throw IOException("Couldn't list ${f.name}")).filter { it.name.endsWith(".json") }
                else -> emptyList()
            }
        }
        .sortedBy { it.name }

    /** A completion as intake stores it. */
    class Head(
        val coreEntry: String,
        val fallbackDoseG: Float?,
        val event: RecipeCompletionFacts?,
        val progress: JsonObject? = null,
    ) {
        val id: String = Json.parseToJsonElement(coreEntry).jsonObject.getValue("id").jsonPrimitive.content
            .also { check(it.isNotBlank() && '/' !in it) { "Recipe head has no native identity" } }

        fun raw(): String = buildJsonObject {
            put("entry", coreEntry)
            put("fallbackDoseG", fallbackDoseG?.let(::JsonPrimitive) ?: JsonNull)
            put("event", event?.let { e ->
                buildJsonObject {
                    put("durationMs", e.durationMs)
                    put("yieldG", e.yieldG)
                    put("peakPressure", e.peakPressure)
                    put("peakTemp", e.peakTemp)
                    put("peakWeightG", e.peakWeightG)
                    put("disposition", e.disposition.name)
                }
            } ?: JsonNull)
            progress?.let { put("progress", it) }
        }.toString()
    }

    private fun writeSynced(file: File, raw: String) = FileOutputStream(file).use { out ->
        out.write(raw.toByteArray(Charsets.UTF_8))
        out.flush()
        out.fd.sync()
    }

    /**
     * Every stored entry, oldest first. A staged copy that never made it
     * into place was never acknowledged (the core still holds that head),
     * so it is not an entry. An entry file that can't be read or parsed is
     * corruption: it throws, so nothing delivers past it.
     */
    @Synchronized
    fun entries(): List<Entry> = entryFiles()
        .map { file ->
            val (seq, id) = file.name.removeSuffix(".json").split("-", limit = 2).let { it[0].toLong() to it[1] }
            val raw = try {
                Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(Files.readAllBytes(file.toPath()))).toString()
            } catch (e: NoSuchFileException) {
                throw IllegalStateException("Recipe capture inbox changed while reading", e)
            }
            runCatching { Entry(id, seq, raw) }.getOrElse { throw IllegalStateException("Corrupt recipe capture inbox entry ${file.name}", it) }
        }

    @Synchronized
    fun head(): Entry? = entries().firstOrNull()

    @Synchronized
    fun size(): Int = entries().size

    /**
     * Store one completion durably under its native identity; returns its
     * entry. An entry already filed under that id (an acknowledgement that
     * didn't land) is returned as is: intake is idempotent. Refuses past
     * [CAPACITY]: that is a capture outage the caller surfaces, with the
     * completion still in the core.
     */
    @Synchronized
    fun append(coreEntry: String, fallbackDoseG: Float?, event: RecipeCompletionFacts?): Entry {
        val head = Head(coreEntry, fallbackDoseG, event)
        appendAll(listOf(head))
        return entries().first { it.id == head.id }
    }

    /**
     * Store [heads] in one durable write: all of them or none (#1047 R4).
     * One already filed under its id is kept as is; past [CAPACITY] none is
     * stored, and every head stays in the core.
     */
    @Synchronized
    fun appendAll(heads: List<Head>) {
        val stored = entries()
        val fresh = heads.filter { h -> stored.none { it.id == h.id } }.distinctBy { it.id }
        if (fresh.isEmpty()) return
        check(stored.size + fresh.size <= capacity) { "Recipe capture inbox is full" }
        val first = (stored.lastOrNull()?.seq ?: 0) + 1
        if (fresh.size == 1) {
            val file = fileOf(first, fresh[0].id)
            val tmp = staged(file)
            writeSynced(tmp, fresh[0].raw())
            SafeFile.beforeRename(tmp)
            if (!tmp.renameTo(file)) throw IOException("couldn't rename ${tmp.name} over ${file.name}")
            return
        }
        val pair = File(dir, "%020d$PAIR".format(first))
        val tmp = staged(pair)
        if (tmp.exists()) tmp.deleteRecursively()
        check(tmp.mkdirs()) { "Couldn't stage ${tmp.name}" }
        fresh.forEachIndexed { i, h -> writeSynced(fileOf(first + i, h.id, tmp), h.raw()) }
        SafeFile.beforeRename(tmp)
        if (!tmp.renameTo(pair)) throw IOException("couldn't rename ${tmp.name} over ${pair.name}")
    }

    /**
     * Record [progress] in [entry]'s own file, in one durable rename; returns
     * the entry as stored now. Only delivery calls it, on the head.
     */
    @Synchronized
    fun update(entry: Entry, progress: JsonObject): Entry {
        val file = entryFiles().singleOrNull { it.name == fileOf(entry.seq, entry.id).name }
            ?: throw IOException("Recipe inbox entry ${entry.id} is gone")
        val raw = JsonObject(Json.parseToJsonElement(entry.raw).jsonObject + ("progress" to progress)).toString()
        val tmp = File(file.parentFile, "${file.name}.tmp")
        writeSynced(tmp, raw)
        SafeFile.beforeRename(tmp)
        if (!tmp.renameTo(file)) throw IOException("couldn't rename ${tmp.name} over ${file.name}")
        return Entry(entry.id, entry.seq, raw)
    }

    /**
     * Store [commit], a change the core numbered for a write now (a detach,
     * a kept discard), behind every entry here: its number follows theirs.
     */
    @Synchronized
    fun appendCommit(commit: JsonObject): Entry {
        val id = "commit-" + java.util.UUID.randomUUID()
        appendAll(listOf(commitHead(id, commit)))
        return entries().first { it.id == id }
    }

    /**
     * Store an older version's journal item [progress] ahead of every entry
     * here, under [id]: it was taken from the inbox before them. Already
     * stored under that id is a no-op.
     */
    @Synchronized
    fun prependLegacy(id: String, progress: JsonObject) {
        val stored = entries()
        if (stored.any { it.id == id }) return
        // No capacity check: the item was taken from this inbox, so it
        // had its place, and the inbox can't drain until it is written.
        val seq = (stored.firstOrNull()?.seq ?: 1) - 1
        check(seq >= 0) { "No room ahead of the recipe inbox's head" }
        val file = fileOf(seq, id)
        val tmp = staged(file)
        writeSynced(tmp, Head(coreEntryOf(id), null, null, progress).raw())
        SafeFile.beforeRename(tmp)
        if (!tmp.renameTo(file)) throw IOException("couldn't rename ${tmp.name} over ${file.name}")
    }

    private fun coreEntryOf(id: String) = buildJsonObject {
        put("id", id)
        put("kind", "commit")
    }.toString()

    private fun commitHead(id: String, commit: JsonObject) =
        Head(coreEntryOf(id), null, null, buildJsonObject { put("commit", commit) })

    /** Remove a delivered entry (absent already is fine: recovery may repeat it).
     * The other entry of its pair stays, alone in the pair's directory. */
    @Synchronized
    fun remove(id: String) {
        val top = dir.listFiles() ?: return
        // Exactly this id: the name is its sequence number, a dash, the id
        // (one id may end another, as an older journal's does its source's).
        fun named(f: File) = f.name.substringAfter('-') == "$id.json"
        top.filter(::named).forEach { Files.deleteIfExists(it.toPath()) }
        for (pair in top.filter { it.name.endsWith(PAIR) && it.isDirectory }) {
            pair.listFiles()?.filter(::named)?.forEach { Files.deleteIfExists(it.toPath()) }
            if (pair.listFiles()?.isEmpty() == true) Files.deleteIfExists(pair.toPath())
        }
    }

    /** Erase: drop every entry and staged copy. */
    @Synchronized
    fun clear() {
        dir.listFiles()?.forEach { it.deleteRecursively() }
    }

    companion object {
        const val DIR_NAME = "recipe-inbox"

        /** Whether [dir] holds any stored entry: an unlistable one counts. */
        fun pending(dir: File): Boolean {
            if (!dir.exists()) return false
            val files = dir.listFiles() ?: return true
            return files.any { it.name.endsWith(".json") || it.name.endsWith(PAIR) }
        }
        private const val PAIR = ".pair"
        /** Completions that may wait for delivery; past this, intake refuses. */
        const val CAPACITY = 64
    }
}
