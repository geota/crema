package coffee.crema.conformance

import coffee.crema.core.beanListViewJson
import coffee.crema.core.listSortKeysJson
import coffee.crema.core.profileLoadVerdictJson
import coffee.crema.core.canDeleteRemoteJson
import coffee.crema.core.canPushShotsJson
import coffee.crema.core.autoBackupDueJson
import coffee.crema.core.backupReminderDueJson
import coffee.crema.core.bagPromptShowsJson
import coffee.crema.core.dialInFromShotJson
import coffee.crema.core.recordDeletedShotsJson
import coffee.crema.core.archivePhotoBindsJson
import coffee.crema.core.archiveReadPlanJson
import coffee.crema.core.bcArchiveImportJson
import coffee.crema.core.importedShotPlanJson
import coffee.crema.core.libraryArchiveImportJson
import coffee.crema.core.profileLibraryViewJson
import coffee.crema.core.rankForPickerJson
import coffee.crema.core.holdsScreenJson
import coffee.crema.core.pressPromptJson
import coffee.crema.core.startPolicyJson
import coffee.crema.core.quickSavePlanJson
import coffee.crema.core.roasterListViewJson
import coffee.crema.core.saveLoadPlanJson
import java.io.File
import java.nio.file.Files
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
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * `fn` → the UniFFI binding that answers it ([ConformanceTest]). Each entry
 * only hands the JSON to the core's bridge and back: an entry that does more
 * than call one binding is a review failure.
 */
val ConformanceDispatch: Map<String, (String) -> String> = mapOf(
    "save_load_plan" to ::saveLoadPlanJson,
    "profile_load_verdict" to ::profileLoadVerdictJson,
    "quick_save_plan" to ::quickSavePlanJson,
    "dial_in_from_shot" to ::dialInFromShotJson,
    "can_push_shots" to ::canPushShotsJson,
    "can_delete_remote" to ::canDeleteRemoteJson,
    "dial_in_from_shot" to ::dialInFromShotJson,
    "record_deleted_shots" to ::recordDeletedShotsJson,
    "backup_reminder_due" to ::backupReminderDueJson,
    "auto_backup_due" to ::autoBackupDueJson,
    "dial_in_from_shot" to ::dialInFromShotJson,
    "profile_library_view" to ::profileLibraryViewJson,
    "rank_for_picker" to ::rankForPickerJson,
    "dial_in_from_shot" to ::dialInFromShotJson,
    "archive_read_plan" to ::archiveReadPlanJson,
    "library_archive_import" to ::libraryArchiveImportJson,
    "bc_archive_import" to ::bcArchiveImportJson,
    "imported_shot_plan" to ::importedShotPlanJson,
    "archive_photo_binds" to ::archivePhotoBindsJson,
    "bag_prompt_shows" to ::bagPromptShowsJson,
    "bean_list_view" to ::beanListViewJson,
    "roaster_list_view" to ::roasterListViewJson,
    "list_sort_keys" to ::listSortKeysJson,
    "holds_screen" to ::holdsScreenJson,
    "start_policy" to ::startPolicyJson,
    "press_prompt" to ::pressPromptJson,
)

/**
 * The shared conformance suite (#652), Android's runner: every vector file in
 * `core/de1-domain/tests/fixtures/conformance/` replayed through the real FFI
 * bindings on the host-built core. The same files run in Rust
 * (`core/de1-domain/tests/conformance.rs`) and on web
 * (`web/src/lib/core/conformance.vitest.ts`), so a rule can't pass on one
 * shell while the other lacks it.
 *
 * - A file whose `fn` isn't in [ConformanceDispatch] fails, naming the file
 *   and the function: adding a vector file makes every shell wire it.
 * - An empty folder, or a file with no cases, fails too.
 * - Cases compare whole JSON values: field order aside, numbers exactly.
 */
class ConformanceTest {
    private val fixtures = File("../../core/de1-domain/tests/fixtures")

    /** The vector folders under the core's `tests/fixtures/`, each replayed in full. */
    private val folders = listOf("conformance")

    @Test
    fun `replays every vector file through the FFI core`() {
        for (folder in folders) {
            assertTrue(replay(File(fixtures, folder), ConformanceDispatch) > 0, folder)
        }
    }

    @Test
    fun `fails on a file whose fn is not dispatched`() {
        val dir = scratch("no_such_fn.json" to """{"fn":"no_such_fn","cases":[{"name":"x","input":{},"expected":{}}]}""")
        val e = assertFailsWith<AssertionError> { replay(dir, ConformanceDispatch) }
        assertTrue(e.message!!.contains("no_such_fn.json: fn `no_such_fn` is not dispatched"), e.message)
    }

    @Test
    fun `names a dispatch entry that went missing`() {
        for (fn in ConformanceDispatch.keys) {
            val e = assertFailsWith<AssertionError> { replay(File(fixtures, "conformance"), ConformanceDispatch - fn) }
            assertTrue(e.message!!.contains("$fn.json: fn `$fn` is not dispatched"), e.message)
        }
    }

    @Test
    fun `fails on an empty folder, a missing one, or a file with no cases`() {
        val empty = scratch()
        assertTrue(assertFailsWith<AssertionError> { replay(empty, ConformanceDispatch) }.message!!.contains("no vector files"))
        assertFailsWith<AssertionError> { replay(File(empty, "missing"), ConformanceDispatch) }
        val noCases = scratch("save_load_plan.json" to """{"fn":"save_load_plan","cases":[]}""")
        val e = assertFailsWith<AssertionError> { replay(noCases, ConformanceDispatch) }
        assertTrue(e.message!!.contains("save_load_plan.json: no cases"), e.message)
    }

    @Test
    fun `reports a wrong answer`() {
        val dir = scratch(
            "profile_load_verdict.json" to
                """{"fn":"profile_load_verdict","cases":[{"name":"shot","input":{"lock":{"shotRunning":true,"guidedBrewRunning":false}},"expected":{"load":true,"message":null}}]}""",
        )
        val e = assertFailsWith<AssertionError> { replay(dir, ConformanceDispatch) }
        assertTrue(e.message!!.contains("profile_load_verdict / shot"), e.message)
    }

    @Test
    fun `compares whole values with numbers by value`() {
        fun j(s: String) = json.parseToJsonElement(s)
        assertTrue(sameJson(j("""{"a":1,"b":[1,{"c":null}]}"""), j("""{"b":[1,{"c":null}],"a":1}""")))
        assertTrue(sameJson(j("19"), j("19.0")))
        assertFalse(sameJson(j("""{"a":1}"""), j("""{"a":1,"b":null}""")))
        assertFalse(sameJson(j("""{"a":null}"""), j("{}")))
        assertFalse(sameJson(j("[1,2]"), j("[2,1]")))
        assertFalse(sameJson(j("1"), j("\"1\"")))
        assertFalse(sameJson(j("true"), j("\"true\"")))
        assertEquals(false, sameJson(j("1"), j("1.5")))
    }

    private val json = Json

    /** Replay every file in [dir]; the number of cases run, or an [AssertionError] listing every failure by file. */
    private fun replay(dir: File, dispatch: Map<String, (String) -> String>): Int {
        val files = dir.listFiles { f -> f.isFile && f.name.endsWith(".json") }
            ?.sortedBy { it.name }
            ?: throw AssertionError("${dir.path}: not a folder")
        if (files.isEmpty()) throw AssertionError("${dir.path}: no vector files")
        val failures = mutableListOf<String>()
        var ran = 0
        for (file in files) {
            val vectors = json.parseToJsonElement(file.readText()).jsonObject
            val fn = vectors.getValue("fn").jsonPrimitive.content
            val call = dispatch[fn]
            if (call == null) {
                failures += "${file.path}: fn `$fn` is not dispatched"
                continue
            }
            val cases = vectors["cases"]?.jsonArray.orEmpty()
            if (cases.isEmpty()) {
                failures += "${file.path}: no cases"
                continue
            }
            for (c in cases) {
                ran++
                val case = c.jsonObject
                val name = case.getValue("name").jsonPrimitive.content
                val expected = case.getValue("expected")
                runCatching { json.parseToJsonElement(call(case.getValue("input").toString())) }
                    .onSuccess { got ->
                        if (!sameJson(got, expected)) failures += "${file.path}: $fn / $name:\n  expected $expected\n  got      $got"
                    }
                    .onFailure { failures += "${file.path}: $fn / $name: error: ${it.message}" }
            }
        }
        if (failures.isNotEmpty()) throw AssertionError(failures.joinToString("\n"))
        return ran
    }

    /** Whole JSON values equal: objects by key set, arrays in order, numbers by value, other scalars exactly. */
    private fun sameJson(a: JsonElement, b: JsonElement): Boolean = when {
        a is JsonNull || b is JsonNull -> a is JsonNull && b is JsonNull
        a is JsonObject && b is JsonObject -> a.keys == b.keys && a.all { (k, v) -> sameJson(v, b.getValue(k)) }
        a is JsonArray && b is JsonArray -> a.size == b.size && a.indices.all { sameJson(a[it], b[it]) }
        a is JsonPrimitive && b is JsonPrimitive -> when {
            a.isString || b.isString -> a.isString == b.isString && a.content == b.content
            else -> {
                val x = a.content.toBigDecimalOrNull()
                val y = b.content.toBigDecimalOrNull()
                if (x != null && y != null) x.compareTo(y) == 0 else a.content == b.content
            }
        }
        else -> false
    }

    private fun scratch(vararg files: Pair<String, String>): File {
        val dir = Files.createTempDirectory("crema-conformance-").toFile().apply { deleteOnExit() }
        for ((name, text) in files) File(dir, name).apply { writeText(text); deleteOnExit() }
        return dir
    }
}
