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
 * 2. Delivery takes the oldest entry, prepares its journal item under the
 *    cut, and removes the entry once that item is durable: the journal item
 *    names this entry's id, so recovery removes an entry whose journal item
 *    survived a kill before the entry was removed.
 *
 * Each entry carries its own completion's frozen context (fallback dose and
 * completion facts), never one resolved again at delivery.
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

    private fun fileOf(seq: Long, id: String) = File(dir, "%020d-%s.json".format(seq, id))
    private fun staged(file: File) = File(dir, "${file.name}.tmp")

    /**
     * Every stored entry, oldest first. A staged copy that never made it
     * into place was never acknowledged (the core still holds that head),
     * so it is not an entry. An entry file that can't be read or parsed is
     * corruption: it throws, so nothing delivers past it.
     */
    @Synchronized
    fun entries(): List<Entry> = (dir.listFiles() ?: throw IOException("Couldn't list the recipe capture inbox"))
        .filter { it.name.endsWith(".json") }
        .sortedBy { it.name }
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
        val stored = entries()
        val id = Json.parseToJsonElement(coreEntry).jsonObject.getValue("id").jsonPrimitive.content
        check(id.isNotBlank() && '/' !in id) { "Recipe head has no native identity" }
        stored.firstOrNull { it.id == id }?.let { return it }
        check(stored.size < capacity) { "Recipe capture inbox is full" }
        val seq = (stored.lastOrNull()?.seq ?: 0) + 1
        val raw = buildJsonObject {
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
        }.toString()
        val file = fileOf(seq, id)
        val tmp = staged(file)
        FileOutputStream(tmp).use { out ->
            out.write(raw.toByteArray(Charsets.UTF_8))
            out.flush()
            out.fd.sync()
        }
        SafeFile.beforeRename(tmp)
        if (!tmp.renameTo(file)) throw IOException("couldn't rename ${tmp.name} over ${file.name}")
        return Entry(id, seq, raw)
    }

    /** Remove a delivered entry (absent already is fine: recovery may repeat it). */
    @Synchronized
    fun remove(id: String) {
        dir.listFiles()?.filter { it.name.endsWith("-$id.json") }?.forEach { Files.deleteIfExists(it.toPath()) }
    }

    /** Erase: drop every entry and staged copy. */
    @Synchronized
    fun clear() {
        dir.listFiles()?.forEach { Files.deleteIfExists(it.toPath()) }
    }

    companion object {
        const val DIR_NAME = "recipe-inbox"

        /** Whether [dir] holds any stored entry: an unlistable one counts. */
        fun pending(dir: File): Boolean {
            if (!dir.exists()) return false
            val files = dir.listFiles() ?: return true
            return files.any { it.name.endsWith(".json") }
        }
        /** Completions that may wait for delivery; past this, intake refuses. */
        const val CAPACITY = 64
    }
}
