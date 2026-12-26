package coffee.crema.beans

import coffee.crema.core.ArchiveFormat
import coffee.crema.core.ArchiveFormatInfo
import coffee.crema.core.ArchivePhoto
import coffee.crema.core.ArchivePhotoBinds
import coffee.crema.core.ArchiveRead
import coffee.crema.core.ArchiveReadPlan
import coffee.crema.core.ArchiveRefusal
import coffee.crema.core.Bean
import coffee.crema.core.BeanImportMerge
import coffee.crema.core.BcArchivePlan
import coffee.crema.core.Grinder
import coffee.crema.core.ImportedShotPlan
import coffee.crema.core.LibraryArchivePlan
import coffee.crema.core.Roaster
import coffee.crema.core.archiveExportFormatsJson
import coffee.crema.core.archivePhotoBindsJson
import coffee.crema.core.archiveReadPlanJson
import coffee.crema.core.bcArchiveImportJson
import coffee.crema.core.bcArchivePlanJson
import coffee.crema.core.importedShotPlanJson
import coffee.crema.core.libraryArchiveImportJson
import coffee.crema.core.libraryArchivePlanJson
import coffee.crema.persist.ImportLimits
import coffee.crema.persist.ImportTooLargeException
import coffee.crema.persist.writeZip
import coffee.crema.restore.BackupEntryLimitException
import coffee.crema.restore.archiveZipNames
import coffee.crema.restore.readArchiveZipEntries
import java.io.File
import java.io.OutputStream
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

/*
 * The bean library's two archives on Android (#612, #613): the Crema library
 * (`.crema.zip`) and the Beanconqueror export (`.zip`). Every rule is the
 * core's (`de1_domain::archive_plan`), the calls web makes, so a file written
 * on one shell imports the same way on the other:
 *
 *  - export: the core plans the records, the entry names and the file name;
 *    this file reads photo bytes and zips through the shell's one writer
 *    ([writeZip]);
 *  - import: the core picks the entries to read (and which picked file wins),
 *    reads the records whole or refuses the file, drops the shots already here
 *    and binds each photo to its bag.
 */

private val archiveJson = Json { ignoreUnknownKeys = true }

/** The two export formats, label and file name, as the core names them. */
fun archiveFormats(): List<ArchiveFormatInfo> =
    archiveJson.decodeFromString(ListSerializer(ArchiveFormatInfo.serializer()), archiveExportFormatsJson())

/** One export format's label, detail and file name. */
fun archiveFormat(format: ArchiveFormat): ArchiveFormatInfo = archiveFormats().first { it.format == format }

/** The file name the save picker suggests: `<stem>-<stamp><extension>`. */
fun archiveFileName(format: ArchiveFormat, stamp: String): String =
    archiveFormat(format).let { "${it.fileStem}-$stamp${it.fileExtension}" }

/** The photo bytes this device holds for the live bags with a photo, by bag id. */
private fun heldPhotos(beans: List<Bean>, photo: (Bean) -> ByteArray?): Map<String, ByteArray> =
    beans.asSequence()
        .filter { it.deletedAt == null && it.imageRef != null }
        .mapNotNull { b -> photo(b)?.takeIf { it.isNotEmpty() }?.let { b.id to it } }
        .toMap(LinkedHashMap())

private fun beansJson(beans: List<Bean>): JsonElement =
    archiveJson.encodeToJsonElement(ListSerializer(Bean.serializer()), beans)

private fun roastersJson(roasters: List<Roaster>): JsonElement =
    archiveJson.encodeToJsonElement(ListSerializer(Roaster.serializer()), roasters)

/** What an export wrote. */
data class ArchiveWritten(val bags: Int, val photos: Int)

/**
 * Write the Crema library archive to [out]: the core's `crema.jsonl`, then
 * `images/<bean id>` for each live bag whose photo [photo] gives.
 */
fun writeLibraryArchive(
    beans: List<Bean>,
    roasters: List<Roaster>,
    grinders: List<Grinder>,
    photo: (Bean) -> ByteArray?,
    nowMs: Long,
    cremaVersion: String,
    out: OutputStream,
): ArchiveWritten {
    val photos = heldPhotos(beans, photo)
    val input = buildJsonObject {
        put("beans", beansJson(beans))
        put("roasters", roastersJson(roasters))
        put("grinders", archiveJson.encodeToJsonElement(ListSerializer(Grinder.serializer()), grinders))
        putJsonArray("photoBeanIds") { photos.keys.forEach { add(JsonPrimitive(it)) } }
        put("nowMs", nowMs)
        put("cremaVersion", cremaVersion)
    }
    val plan = archiveJson.decodeFromString(LibraryArchivePlan.serializer(), libraryArchivePlanJson(input.toString()))
    val entries = listOf(plan.jsonlEntry to plan.jsonl.toByteArray(Charsets.UTF_8)) +
        plan.imageEntries.mapNotNull { e -> photos[e.beanId]?.let { e.entry to it } }
    writeZip(out, entries)
    return ArchiveWritten(plan.bagCount.toInt(), entries.size - 1)
}

/**
 * Write the Beanconqueror archive to [out]: the core's `Beanconqueror.json`
 * (live bags, roasters, and [shots] as brews: each the core's `StoredShot`
 * JSON with its `bean` snapshot; deleted ones are left out by the core), then
 * one photo per live bag whose photo [photo] gives, named in its attachments.
 */
fun writeBeanconquerorArchive(
    beans: List<Bean>,
    roasters: List<Roaster>,
    shots: List<JsonObject>,
    photo: (Bean) -> ByteArray?,
    nowMs: Long,
    out: OutputStream,
): ArchiveWritten {
    val photos = heldPhotos(beans, photo)
    val input = buildJsonObject {
        put("beans", beansJson(beans))
        put("roasters", roastersJson(roasters))
        put("shots", JsonArray(shots))
        putJsonArray("photoBeanIds") { photos.keys.forEach { add(JsonPrimitive(it)) } }
        // Each photo's first bytes: the core names a minted photo by what it is (#704).
        put(
            "photoHeads",
            buildJsonObject {
                photos.forEach { (id, bytes) -> putJsonArray(id) { bytes.take(photoHeadBytes).forEach { add(JsonPrimitive(it.toInt() and 0xff)) } } }
            },
        )
        put("nowMs", nowMs)
    }
    val plan = archiveJson.decodeFromString(BcArchivePlan.serializer(), bcArchivePlanJson(input.toString()))
    val entries = listOf(plan.mainEntry to plan.mainJson.toByteArray(Charsets.UTF_8)) +
        plan.photoEntries.mapNotNull { e -> photos[e.beanId]?.let { e.entry to it } }
    writeZip(out, entries)
    return ArchiveWritten(plan.bagCount.toInt(), entries.size - 1)
}

// ── Import ──────────────────────────────────────────────────────────────

/** How many of a photo's first bytes the core reads for its type (`photoHeads`, #704). */
private val photoHeadBytes: Int by lazy {
    archiveJson.decodeFromString(coffee.crema.core.ArchiveLayout.serializer(), coffee.crema.core.archiveLayoutJson()).photoHeadBytes.toInt()
}

/** An import refused whole: nothing of it is applied. [message] is the core's, for the user. */
class ArchiveRefused(message: String) : Exception(message)

/** A picked file read whole: the core's import plan (records), and each photo with its bytes. */
class ReadArchive(
    val format: ArchiveFormat,
    val filename: String,
    /** The core's `ImportPlan` JSON: `beans`, `roasters`, `grinders`, `shots`, `diagnostics`. */
    val plan: JsonObject,
    /** Each photo's incoming bag. */
    val photos: List<ArchivePhoto>,
    /** Photo bytes by [ArchivePhoto.source]. */
    val photoBytes: Map<String, ByteArray>,
    /** Beanconqueror barista-mode brews were beside the file: not imported (#704). */
    val baristaModeSkipped: Boolean = false,
) {
    private fun <T> list(key: String, ser: kotlinx.serialization.KSerializer<T>): List<T> =
        archiveJson.decodeFromJsonElement(ListSerializer(ser), plan[key] ?: JsonArray(emptyList()))

    val beans: List<Bean> by lazy { list("beans", Bean.serializer()) }
    val roasters: List<Roaster> by lazy { list("roasters", Roaster.serializer()) }
    val grinders: List<Grinder> by lazy { list("grinders", Grinder.serializer()) }

    /** The core's `ImportedShot` objects, in file order. */
    val shots: List<JsonObject> by lazy {
        (plan["shots"] as? JsonArray)?.mapNotNull { it as? JsonObject } ?: emptyList()
    }
}

private fun askPlan(entries: List<String>, siblings: List<String>? = null): ArchiveRead {
    val input = buildJsonObject {
        putJsonArray("entries") { entries.forEach { add(JsonPrimitive(it)) } }
        if (siblings != null) put("zip", buildJsonObject { putJsonArray("siblings") { siblings.forEach { add(JsonPrimitive(it)) } } })
    }
    val read = archiveJson.decodeFromString(ArchiveRead.serializer(), archiveReadPlanJson(input.toString()))
    read.refusal?.let { throw ArchiveRefused(it.message) }
    if (read.plan == null && read.openZip == null) throw ArchiveRefused("Nothing to import in that file.")
    return read
}

/** The core's `ArchiveImport` JSON: its plan, or its refusal thrown. */
private fun accepted(outJson: String): Pair<JsonObject, List<ArchivePhoto>> {
    val out = archiveJson.parseToJsonElement(outJson).jsonObject
    (out["refusal"] as? JsonObject)?.let {
        throw ArchiveRefused(archiveJson.decodeFromJsonElement(ArchiveRefusal.serializer(), it).message)
    }
    val plan = out["plan"] as? JsonObject ?: throw ArchiveRefused("Nothing to import in that file.")
    val photos = archiveJson.decodeFromJsonElement(ListSerializer(ArchivePhoto.serializer()), out["photos"] ?: JsonArray(emptyList()))
    return plan to photos
}

/** The planned entries read through [text] / [bytes], then the core's records and photos. */
private fun readPlanned(
    plan: ArchiveReadPlan,
    filename: String,
    nowMs: Long,
    text: (String) -> String,
    bytes: (String) -> ByteArray?,
): ReadArchive {
    val (core, photos) = if (plan.format == ArchiveFormat.CremaLibrary) {
        val input = buildJsonObject {
            put("entry", plan.mainEntry)
            put("jsonl", text(plan.mainEntry))
            put("imageEntries", archiveJson.encodeToJsonElement(ListSerializer(coffee.crema.core.ArchiveEntry.serializer()), plan.imageEntries))
        }
        accepted(libraryArchiveImportJson(input.toString()))
    } else {
        val input = buildJsonObject {
            put("texts", buildJsonObject { (listOf(plan.mainEntry) + plan.chunkEntries).forEach { put(it, text(it)) } })
            putJsonArray("photoFiles") { plan.photoEntries.forEach { add(JsonPrimitive(it)) } }
            put("nowMs", nowMs)
        }
        accepted(bcArchiveImportJson(input.toString()))
    }
    val photoBytes = photos.mapNotNull { p -> bytes(p.source)?.let { p.source to it } }.toMap()
    return ReadArchive(plan.format, filename, core, photos, photoBytes, plan.baristaModeSkipped == true)
}

/**
 * A picked file's name as the core's read plan reads it: [shown] (the
 * provider's display name, else the Uri's last segment). A zip whose name
 * doesn't say so (some providers drop the extension) gets `.zip`, so the plan
 * opens it. A Crema library JSONL (its first line the `crema/v1` header)
 * whose name doesn't end in `.jsonl` gets it (#704, from the #722 review): a
 * name that lost its extension gains `.jsonl`, and the `.json` a provider
 * appends to `x.crema.jsonl` comes off.
 */
fun pickedArchiveName(shown: String?, bytes: ByteArray): String {
    val name = shown?.takeIf { it.isNotBlank() } ?: "import"
    val lower = name.lowercase()
    val isZip = bytes.size >= 4 && bytes[0] == 0x50.toByte() && bytes[1] == 0x4B.toByte() &&
        bytes[2] == 0x03.toByte() && bytes[3] == 0x04.toByte()
    return when {
        isZip -> if (lower.endsWith(".zip")) name else "$name.zip"
        lower.endsWith(".jsonl") || !startsWithLibraryHeader(bytes) -> name
        lower.endsWith(".jsonl.json") -> name.dropLast(".json".length)
        else -> "$name.jsonl"
    }
}

/** The longest first line [startsWithLibraryHeader] reads: a header is short. */
private const val HEADER_LINE_MAX = 64 * 1024

/** Whether [bytes]' first line is a JSON object whose `kind` is `crema/v1`. */
private fun startsWithLibraryHeader(bytes: ByteArray): Boolean {
    val end = bytes.indexOfFirst { it == '\n'.code.toByte() }.let { if (it < 0) bytes.size else it }
    if (end > HEADER_LINE_MAX) return false
    val line = bytes.copyOfRange(0, end).toString(Charsets.UTF_8).removePrefix("\uFEFF")
    val kind = runCatching { (archiveJson.parseToJsonElement(line).jsonObject["kind"] as? JsonPrimitive)?.content }.getOrNull()
    return kind == "crema/v1"
}

/** The zip being read, in the cache directory, starts with this. */
internal const val ARCHIVE_TEMP_PREFIX = "archive"

/**
 * Read one picked file ([name], its [bytes]): which file kind it is and what
 * to read from it are the core's (`archive_read_plan`), a damaged or partial
 * file is refused ([ArchiveRefused]) before anything is returned.
 */
internal fun readArchive(
    name: String, bytes: ByteArray, nowMs: Long,
    maxZipEntries: Int = ImportLimits.MAX_ENTRIES * 2,
): ReadArchive {
    val read = askPlan(listOf(name))
    val zip = read.openZip
    if (zip == null) {
        val plan = read.plan!!
        val text = bytes.toString(Charsets.UTF_8)
        return readPlanned(plan, name, nowMs, text = { if (it == name) text else throw ArchiveRefused("$it can't be read; nothing was imported.") }, bytes = { null })
    }
    // Read through the zip's central directory, as the web reads it and as a
    // backup is read (#704): the two shells list a crafted zip alike, and
    // nothing is inflated but the entries the plan reads.
    val file = File.createTempFile(ARCHIVE_TEMP_PREFIX, ".zip")
    val entries = try {
        file.writeBytes(bytes)
        val names = try {
            archiveZipNames(file, maxZipEntries)
        } catch (e: BackupEntryLimitException) {
            throw ImportTooLargeException("The archive lists more than ${e.maxEntries} files and folders, too many to import.")
        } catch (e: Exception) {
            throw ArchiveRefused("\"$name\" isn't a readable zip archive; nothing was imported.")
        }
        val plan = askPlan(names, zip.siblings).plan ?: throw ArchiveRefused("Nothing to import in \"$name\".")
        val inZip = names.toHashSet()
        val wanted = (listOf(plan.mainEntry) + plan.chunkEntries + plan.imageEntries.map { it.entry } + plan.photoEntries)
            .filter { it in inZip }
            .toHashSet()
        val got = try {
            readArchiveZipEntries(
                file, wanted, maxZipEntries,
                maxEntryBytes = ImportLimits.MAX_ENTRY_BYTES,
                maxTotalBytes = ImportLimits.MAX_TOTAL_BYTES,
            )
        } catch (e: ImportTooLargeException) {
            throw e
        } catch (e: Exception) {
            throw ArchiveRefused("\"$name\" is damaged and can't be unpacked; nothing was imported.")
        }
        wanted.firstOrNull { it !in got }?.let {
            throw ArchiveRefused("\"$name\" is damaged: $it can't be read; nothing was imported.")
        }
        plan to got
    } finally {
        file.delete()
    }
    val (plan, got) = entries
    return readPlanned(
        plan, name, nowMs,
        text = { got.getValue(it).toString(Charsets.UTF_8) },
        bytes = { got[it] },
    )
}

/** A shot already here, as the dedupe sees it. */
data class ShotKey(val completedAtMs: Long, val beanName: String?)

/** What applying a read archive changes. */
class ArchiveApplyPlan(
    val merge: BeanImportMerge,
    /** The core `ImportedShot` objects that aren't here yet, in file order. */
    val shots: List<JsonObject>,
    val shotDuplicates: Int,
    /** The import's shots deleted here (on the deleted-shots ledger), left out (#729). */
    val shotsDeleted: Int,
    /** `beanId` is the bag the photo lands on; `source` keys [ReadArchive.photoBytes]. */
    val photoBinds: List<ArchivePhoto>,
) {
    /** The same, leaving the bags it would update as they are, their photos too. */
    fun withoutBagUpdates(): ArchiveApplyPlan {
        val left = merge.updatedBeans.mapTo(HashSet()) { it.id }
        return ArchiveApplyPlan(merge.copy(updatedBeans = emptyList()), shots, shotDuplicates, shotsDeleted, photoBinds.filterNot { it.beanId in left })
    }
}

/**
 * Merge the records into the library (every row, tombstones included), drop
 * the shots already here ([existing], every stored row) or deleted here
 * ([deleted], the ledger) and bind the photos:
 * the core's rules, as web plans them.
 */
fun planArchiveApply(
    read: ReadArchive,
    libBeans: List<Bean>,
    libRoasters: List<Roaster>,
    libGrinders: List<Grinder>,
    existing: List<ShotKey>,
    /** The deleted-shots ledger's keys: an import's copy of one is left out
     *  and counted apart from the duplicates. */
    deleted: List<ShotKey> = emptyList(),
    /** Whether a library bag has its photo (the controller also checks its file is there). */
    hasPhoto: (Bean) -> Boolean = { it.imageRef != null },
): ArchiveApplyPlan {
    val merge = mergeBeanImport(read.beans, read.roasters, libBeans, libRoasters, wireGrinders = read.grinders, libGrinders = libGrinders)
    fun key(at: Long?, name: String?) = buildJsonObject {
        put("completedAt", at ?: 0L)
        put("beanName", name?.let { JsonPrimitive(it) } ?: JsonNull)
    }
    val shotInput = buildJsonObject {
        put("incoming", buildJsonArray {
            for (s in read.shots) {
                val at = (s["storedShot"] as? JsonObject)?.get("completedAt")?.let { (it as? JsonPrimitive)?.content?.toDoubleOrNull()?.toLong() }
                val name = (s["beanName"] as? JsonPrimitive)?.takeIf { it.isString }?.content
                add(key(at, name))
            }
        })
        put("existing", buildJsonArray { existing.forEach { add(key(it.completedAtMs, it.beanName)) } })
        put("deleted", buildJsonArray { deleted.forEach { add(key(it.completedAtMs, it.beanName)) } })
    }
    val shotPlan = archiveJson.decodeFromString(ImportedShotPlan.serializer(), importedShotPlanJson(shotInput.toString()))
    val bindInput = buildJsonObject {
        put("photos", archiveJson.encodeToJsonElement(ListSerializer(ArchivePhoto.serializer()), read.photos))
        put("beanIdRemap", JsonObject(merge.beanIdRemap.mapValues { JsonPrimitive(it.value) }))
        putJsonArray("importedBeanIds") { (merge.newBeans + merge.updatedBeans).forEach { add(JsonPrimitive(it.id)) } }
        putJsonArray("libraryBeansWithoutPhoto") {
            libBeans.filter { it.deletedAt == null && !hasPhoto(it) }.forEach { add(JsonPrimitive(it.id)) }
        }
    }
    val binds = archiveJson.decodeFromString(ArchivePhotoBinds.serializer(), archivePhotoBindsJson(bindInput.toString()))
    return ArchiveApplyPlan(
        merge = merge,
        shots = shotPlan.keep.map { read.shots[it.toInt()] },
        shotDuplicates = shotPlan.duplicates.toInt(),
        shotsDeleted = (shotPlan.deleted ?: 0u).toInt(),
        photoBinds = binds.binds,
    )
}
