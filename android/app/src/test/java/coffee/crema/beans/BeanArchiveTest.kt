package coffee.crema.beans

import coffee.crema.core.ArchiveFormat
import coffee.crema.core.Bean
import coffee.crema.core.Grinder
import coffee.crema.core.Roaster
import coffee.crema.core.ShotBean
import coffee.crema.history.StoredShot
import coffee.crema.visualizer.wireShotJson
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.zip.ZipInputStream
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue

/**
 * The bean-library archives on Android (#612, #613), over the host build of
 * the core: the export goldens the core pins
 * (`core/de1-domain/tests/fixtures/archives/`, the `golden.json` files, replayed by Rust
 * and web too) through Android's export and its zip writer; round trips back
 * through the import; the same file imported twice; web's archives
 * (the `web-` zips there, written by web's export) imported here with their photos; and
 * damaged, partial and older files.
 */
class BeanArchiveTest {
    private val json = Json { ignoreUnknownKeys = true }
    private val fixtures = File("../../core/de1-domain/tests/fixtures")
    private val library = json.parseToJsonElement(File(fixtures, "archives/library.json").readText()).jsonObject

    private fun <T> list(key: String, ser: kotlinx.serialization.KSerializer<T>): List<T> =
        json.decodeFromJsonElement(ListSerializer(ser), library.getValue(key))

    private val beans = list("beans", Bean.serializer())
    private val roasters = list("roasters", Roaster.serializer())
    private val grinders = list("grinders", Grinder.serializer())
    private val fixtureShots = library.getValue("shots").jsonArray.map { it.jsonObject }
    private val nowMs = library.getValue("nowMs").jsonPrimitive.content.toLong()
    private val photoIds = library.getValue("photoBeanIds").jsonArray.map { it.jsonPrimitive.content }.toSet()

    /** The fixture's photos: bytes naming their bag, for the listed bags. */
    private val photo: (Bean) -> ByteArray? = { b -> if (b.id in photoIds) "photo of ${b.id}".toByteArray() else null }

    private fun libraryZip(): ByteArray = ByteArrayOutputStream().also {
        writeLibraryArchive(beans, roasters, grinders, photo, nowMs, "fixture", it)
    }.toByteArray()

    private fun bcZip(shots: List<JsonObject> = fixtureShots): ByteArray = ByteArrayOutputStream().also {
        writeBeanconquerorArchive(beans, roasters, shots, photo, nowMs, it)
    }.toByteArray()

    /** A zip's entries in order, with their bytes. */
    private fun unzip(bytes: ByteArray): LinkedHashMap<String, ByteArray> {
        val out = LinkedHashMap<String, ByteArray>()
        ZipInputStream(bytes.inputStream()).use { zin ->
            var e = zin.nextEntry
            while (e != null) {
                out[e.name] = zin.readBytes()
                e = zin.nextEntry
            }
        }
        return out
    }

    private fun golden(name: String): JsonObject =
        json.parseToJsonElement(File(fixtures, "archives/$name").readText()).jsonObject

    /** Whole JSON values, numbers by value (as the conformance runners compare). */
    private fun sameJson(a: JsonElement, b: JsonElement): Boolean = when {
        a is JsonNull || b is JsonNull -> a is JsonNull && b is JsonNull
        a is JsonObject && b is JsonObject -> a.keys == b.keys && a.all { (k, v) -> sameJson(v, b.getValue(k)) }
        a is JsonArray && b is JsonArray -> a.size == b.size && a.indices.all { sameJson(a[it], b[it]) }
        a is JsonPrimitive && b is JsonPrimitive ->
            if (a.isString || b.isString) a.isString == b.isString && a.content == b.content
            else a.content == b.content || a.content.toDoubleOrNull() == b.content.toDoubleOrNull()
        else -> false
    }

    private fun assertSameJson(want: JsonElement, got: JsonElement, what: String) =
        assertTrue(sameJson(want, got), "$what differs from the core golden:\n  want $want\n  got  $got")

    // ── Export goldens ──────────────────────────────────────────────────

    @Test
    fun `the Beanconqueror archive matches the core golden`() {
        val entries = unzip(bcZip())
        val want = golden("beanconqueror.golden.json")
        assertEquals(want.getValue("entries").jsonArray.map { it.jsonPrimitive.content }, entries.keys.toList())
        assertSameJson(want.getValue("main"), json.parseToJsonElement(entries.getValue("Beanconqueror.json").decodeToString()), "Beanconqueror.json")
        assertEquals("photo of bean:a", entries.getValue("photo_a.jpg").decodeToString())
    }

    @Test
    fun `the Crema library archive matches the core golden`() {
        val entries = unzip(libraryZip())
        val want = golden("crema-library.golden.json")
        assertEquals(want.getValue("entries").jsonArray.map { it.jsonPrimitive.content }, entries.keys.toList())
        val lines = JsonArray(entries.getValue("crema.jsonl").decodeToString().trimEnd().lines().map { json.parseToJsonElement(it) })
        assertSameJson(want.getValue("main"), lines, "crema.jsonl")
        assertEquals("photo of bean:b", entries.getValue("images/bean:b").decodeToString())
    }

    @Test
    fun `the file names and labels are the core's`() {
        assertEquals("crema-library-20261203-1200.crema.zip", archiveFileName(ArchiveFormat.CremaLibrary, "20261203-1200"))
        assertEquals("crema-to-beanconqueror-x.zip", archiveFileName(ArchiveFormat.Beanconqueror, "x"))
        assertEquals("Crema library (.zip)", archiveFormat(ArchiveFormat.CremaLibrary).label)
    }

    // ── Round trips and importing twice ─────────────────────────────────

    /** A library and history, applied the way [coffee.crema.ui.LibraryController] applies an import. */
    private class Shell {
        var beans = listOf<Bean>()
        var roasters = listOf<Roaster>()
        var grinders = listOf<Grinder>()
        val shots = mutableListOf<ShotKey>()
        val photos = HashMap<String, String>()

        fun import(name: String, bytes: ByteArray): Triple<Int, Int, Int> {
            val read = readArchive(name, bytes, 1_795_000_000_000)
            val plan = planArchiveApply(read, beans, roasters, grinders, shots.toList())
            val m = plan.merge
            beans = beans.filterNot { b -> (m.updatedBeans + m.newBeans).any { it.id == b.id } } + m.updatedBeans + m.newBeans
            roasters = roasters.filterNot { r -> (m.updatedRoasters + m.newRoasters).any { it.id == r.id } } + m.updatedRoasters + m.newRoasters
            grinders = grinders + m.newGrinders
            for (s in plan.shots) {
                val at = (s["storedShot"] as JsonObject).getValue("completedAt").jsonPrimitive.content.toDouble().toLong()
                shots += ShotKey(at, (s["beanName"] as? JsonPrimitive)?.content)
            }
            for (bind in plan.photoBinds) {
                photos[bind.beanId] = read.photoBytes.getValue(bind.source).decodeToString()
                beans = beans.map { if (it.id == bind.beanId) it.copy(imageRef = "file:bean-image:${it.id}") else it }
            }
            return Triple(m.newBeans.size, plan.shots.size, plan.photoBinds.size)
        }
    }

    @Test
    fun `a Beanconqueror archive imports back with its brews and photos, and only once`() {
        val shell = Shell()
        assertEquals(Triple(3, 2, 2), shell.import("crema-to-beanconqueror.zip", bcZip()))
        assertEquals("photo of bean:b", shell.photos["bean:b"])
        assertEquals(Triple(0, 0, 0), shell.import("crema-to-beanconqueror.zip", bcZip()))
        assertEquals(3, shell.beans.size)
        assertEquals(2, shell.shots.size)
    }

    @Test
    fun `a Crema library archive imports back whole, and only once`() {
        val shell = Shell()
        assertEquals(Triple(3, 0, 2), shell.import("crema-library.crema.zip", libraryZip()))
        assertEquals(listOf("washed"), shell.beans.first { it.id == "bean:a" }.tags)
        assertEquals(listOf("grinder:niche"), shell.grinders.map { it.id })
        assertEquals(Triple(0, 0, 0), shell.import("crema-library.crema.zip", libraryZip()))
    }

    @Test
    fun `shots exported from Android and imported back where they are add nothing`() {
        // The real export path: stored rows (with milliseconds) as the core's StoredShot JSON.
        val stored = listOf(
            StoredShot(id = "s1", completedAtMs = 1_789_100_000_123, durationMs = 28_500, doseG = 18f, bean = ShotBean(beanId = "bean:a", name = "Halo Hambela")),
            StoredShot(id = "s2", completedAtMs = 1_789_200_000_456, durationMs = 31_000, doseG = 18.5f, bean = ShotBean(beanId = "bean:b", name = "Gesha Village")),
        )
        val zip = bcZip(stored.map { wireShotJson(it) })
        val shell = Shell().apply { shots += stored.map { ShotKey(it.completedAtMs, it.bean?.name) } }
        assertEquals(0, shell.import("crema-to-beanconqueror.zip", zip).second)
    }

    // ── Web's archives ──────────────────────────────────────────────────

    @Test
    fun `web's Crema library zip imports here with its photos`() {
        val shell = Shell()
        val bytes = File(fixtures, "archives/web-library.crema.zip").readBytes()
        assertEquals(Triple(3, 0, 2), shell.import("crema-library-20261203-1200.crema.zip", bytes))
        assertEquals("photo of bean:a", shell.photos["bean:a"])
        assertEquals("photo of bean:b", shell.photos["bean:b"])
        assertEquals("file:bean-image:bean:a", shell.beans.first { it.id == "bean:a" }.imageRef)
    }

    @Test
    fun `web's Beanconqueror zip imports here with its brews and photos`() {
        val shell = Shell()
        val bytes = File(fixtures, "archives/web-beanconqueror.zip").readBytes()
        assertEquals(Triple(3, 2, 2), shell.import("crema-to-beanconqueror.zip", bytes))
        assertEquals("photo of bean:a", shell.photos["bean:a"])
    }

    // ── Damaged, partial and older files ────────────────────────────────

    private fun refused(name: String, bytes: ByteArray, message: String) {
        val e = assertFailsWith<ArchiveRefused> { readArchive(name, bytes, 1) }
        assertTrue(e.message!!.contains(message), e.message)
    }

    private fun zipOf(vararg entries: Pair<String, String>): ByteArray = ByteArrayOutputStream().also { out ->
        coffee.crema.persist.writeZip(out, entries.map { (n, t) -> n to t.toByteArray() })
    }.toByteArray()

    @Test
    fun `a damaged or partial archive is refused whole`() {
        refused("x.zip", "PK\u0003\u0004 not really a zip".toByteArray(), "isn't a readable zip")
        refused("x.zip", zipOf("notes.txt" to "hi"), "no crema.jsonl or Beanconqueror.json")
        refused("b.crema.zip", zipOf("backup.jsonl" to "{}"), "full Crema backup")
        val lines = unzip(libraryZip()).getValue("crema.jsonl").decodeToString().trimEnd().lines()
        refused("cut.crema.zip", zipOf("crema.jsonl" to lines.dropLast(1).joinToString("\n")), "lists 3 bags but holds 2")
        refused(
            "bc.zip",
            zipOf("Beanconqueror.json" to "{\"BEANS\":[]}", "Beanconqueror_Beans_1.json" to "[]", "Beanconqueror_Beans_3.json" to "[]"),
            "Beanconqueror_Beans_2.json is missing",
        )
    }

    @Test
    fun `an otherwise readable archive past the entry cap gets the size message`() {
        val zip = zipOf("Beanconqueror.json" to "{\"BEANS\":[]}", "notes.txt" to "hello")
        assertTrue(readArchive("library.zip", zip, 1, maxZipEntries = 2).beans.isEmpty())
        val error = assertFailsWith<coffee.crema.persist.ImportTooLargeException> {
            readArchive("library.zip", zip, 1, maxZipEntries = 1)
        }
        assertEquals("The archive lists more than 1 files and folders, too many to import.", error.message)
    }

    @Test
    fun `an older Android crema jsonl still imports`() {
        val text = File(fixtures, "beans/android-beans.crema.jsonl").readBytes()
        assertEquals(2, Shell().import("crema-beans.crema.jsonl", text).first)
    }

    @Test
    fun `a picked zip whose name lost its extension is opened as a zip`() {
        val zip = libraryZip()
        assertEquals("export.zip", pickedArchiveName("export", zip))
        assertEquals("crema-library.crema.zip", pickedArchiveName("crema-library.crema.zip", zip))
        assertEquals("import.zip", pickedArchiveName(null, zip))
        assertEquals("beans.crema.jsonl", pickedArchiveName("beans.crema.jsonl", "{}".toByteArray()))
        assertEquals(3, Shell().import(pickedArchiveName("export", zip), zip).first)
    }

    @Test
    fun `a picked crema jsonl whose name lost or gained an extension is read as one (#704)`() {
        val text = File(fixtures, "beans/android-beans.crema.jsonl").readBytes()
        assertEquals("export.jsonl", pickedArchiveName("export", text))
        assertEquals("x.crema.jsonl", pickedArchiveName("x.crema.jsonl.json", text))
        assertEquals("x.crema.jsonl", pickedArchiveName("x.crema.jsonl", text))
        assertEquals("import.jsonl", pickedArchiveName(null, text))
        assertEquals(2, Shell().import(pickedArchiveName("x.crema.jsonl.json", text), text).first)
        // Anything else keeps its name: a Beanconqueror export, a backup.
        assertEquals("Beanconqueror.json", pickedArchiveName("Beanconqueror.json", "{\"BEANS\":[]}".toByteArray()))
        assertEquals("b", pickedArchiveName("b", "{\"kind\":\"crema-backup/v1\"}\n".toByteArray()))
    }

    /**
     * #704 (the #722 review): a picked zip is listed and read through its
     * central directory, as on the web. An entry the plan doesn't read is
     * never inflated, so one whose bytes are garbage changes nothing; the old
     * local-header walk inflated every entry and refused the whole zip.
     */
    @Test
    fun `an entry the import doesn't read is never inflated`() {
        val out = ByteArrayOutputStream()
        java.util.zip.ZipOutputStream(out).use { zout ->
            for ((name, data) in unzip(libraryZip())) {
                zout.putNextEntry(java.util.zip.ZipEntry(name))
                zout.write(data)
                zout.closeEntry()
            }
            zout.putNextEntry(java.util.zip.ZipEntry("notes.bin"))
            zout.write(ByteArray(4096) { (it * 31).toByte() })
            zout.closeEntry()
        }
        val zip = out.toByteArray()
        // Garble notes.bin's deflated bytes, past its local header.
        val name = "notes.bin".toByteArray()
        val at = (0 until zip.size - name.size).first { i ->
            zip[i] == 0x50.toByte() && zip[i + 1] == 0x4B.toByte() && zip[i + 2] == 0x03.toByte() && zip[i + 3] == 0x04.toByte() &&
                zip.copyOfRange(i + 30, i + 30 + name.size).contentEquals(name)
        }
        for (i in at + 30 + name.size + 4 until at + 30 + name.size + 40) zip[i] = 0xFF.toByte()
        val walked = runCatching { unzip(zip) }
        assertTrue(walked.isFailure, "the local-header walk refuses it")
        assertEquals(3, Shell().import("export.zip", zip).first)
    }

    @Test
    fun `a shot deleted here is left out and counted apart from the duplicates (#729)`() {
        val read = readArchive("crema-to-beanconqueror.zip", bcZip(), 1_795_000_000_000)
        val keys = read.shots.map { s ->
            val at = (s["storedShot"] as JsonObject).getValue("completedAt").jsonPrimitive.content.toDouble().toLong()
            ShotKey(at, (s["beanName"] as? JsonPrimitive)?.content)
        }
        assertEquals(2, keys.size)
        val plan = planArchiveApply(read, emptyList(), emptyList(), emptyList(), existing = keys.take(1), deleted = keys)
        assertEquals(0, plan.shots.size)
        // Already here counts as a duplicate, even when it's on the ledger too.
        assertEquals(1, plan.shotDuplicates)
        assertEquals(1, plan.shotsDeleted)
    }

    @Test
    fun `Beanconqueror barista-mode brews beside the file are named in the read (#704)`() {
        assertFalse(readArchive("bc.zip", bcZip(), 1_795_000_000_000).baristaModeSkipped)
        val withBarista = ByteArrayOutputStream().also { out ->
            java.util.zip.ZipOutputStream(out).use { zout ->
                for ((name, data) in unzip(bcZip()) + ("Beanconqueror_Baristamode_1.json" to "[]".toByteArray())) {
                    zout.putNextEntry(java.util.zip.ZipEntry(name))
                    zout.write(data)
                    zout.closeEntry()
                }
            }
        }.toByteArray()
        val read = readArchive("bc.zip", withBarista, 1_795_000_000_000)
        assertTrue(read.baristaModeSkipped)
        assertEquals(3, read.beans.size, "the rest still imports")
    }

    @Test
    fun `a minted photo name takes its photo's type (#704)`() {
        val png = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, 1, 2, 3)
        val zip = ByteArrayOutputStream().also {
            writeBeanconquerorArchive(beans, roasters, fixtureShots, { b -> if (b.id == "bean:a") png else null }, nowMs, it)
        }.toByteArray()
        val entries = unzip(zip)
        assertEquals(listOf("Beanconqueror.json", "photo_a.png"), entries.keys.toList())
        assertTrue(entries.getValue("photo_a.png").contentEquals(png))
        assertTrue(entries.getValue("Beanconqueror.json").decodeToString().contains("photo_a.png"))
    }

    // ── A stashed photo name is never trusted (#704, security) ─────────

    @Test
    fun `a bag stashing Beanconqueror_json, a chunk name or notes_txt gets a minted photo, and the main file stays whole`() {
        fun stash(name: String) = json.parseToJsonElement("""{"beanconqueror":{"photo_filenames":["$name"]}}""")
        val tricky = beans.map { b ->
            when (b.id) {
                "bean:a" -> b.copy(metadata = stash("Beanconqueror.json"))
                "bean:b" -> b.copy(metadata = stash("Beanconqueror_Brews_2.json"))
                "bean:c" -> b.copy(metadata = stash("notes.txt"), imageRef = "file:bean-image:bean:c")
                else -> b
            }
        }
        val out = ByteArrayOutputStream()
        writeBeanconquerorArchive(tricky, roasters, fixtureShots, { b -> "photo of ${b.id}".toByteArray() }, nowMs, out)
        val entries = unzip(out.toByteArray())
        assertEquals(listOf("Beanconqueror.json", "photo_a.jpg", "photo_b.jpg", "photo_c.jpg"), entries.keys.toList())
        val main = json.parseToJsonElement(entries.getValue("Beanconqueror.json").decodeToString()).jsonObject
        assertEquals(3, main.getValue("BEANS").jsonArray.size, "the main file is whole")
    }

    @Test
    fun `the zip writer refuses a second entry of one name`() {
        val e = assertFailsWith<IllegalArgumentException> {
            coffee.crema.persist.writeZip(ByteArrayOutputStream(), listOf("Beanconqueror.json" to "{}".toByteArray(), "Beanconqueror.json" to "x".toByteArray()))
        }
        assertTrue(e.message!!.contains("already holds Beanconqueror.json"), e.message)
    }

    @Test
    fun `a bag with a photo ref but no photo file takes the import's photo again`() {
        val shell = Shell()
        shell.import("crema-library.crema.zip", libraryZip())
        val read = readArchive("crema-library.crema.zip", libraryZip(), 1)
        val refs = planArchiveApply(read, shell.beans, shell.roasters, shell.grinders, emptyList())
        assertEquals(0, refs.photoBinds.size, "a ref alone counts as a photo by default")
        // The controller also checks the file: a write that failed left a ref and no file.
        val files = planArchiveApply(read, shell.beans, shell.roasters, shell.grinders, emptyList(), hasPhoto = { false })
        assertEquals(listOf("bean:a", "bean:b"), files.photoBinds.map { it.beanId })
    }
}
