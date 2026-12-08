package coffee.crema.conformance

import java.io.File
import java.lang.reflect.InvocationTargetException
import java.lang.reflect.Modifier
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

/** `fn` → the binding that answers it, or `null` when there is none. */
private typealias Dispatch = (String) -> ((String) -> String)?

/**
 * The Kotlin facade UniFFI generates for de1-ffi's top-level functions
 * (`coffee/crema/core/de1_ffi.kt`), where every `#[uniffi::export] fn x_json`
 * lands as `xJson(String): String`.
 */
private const val BINDINGS_CLASS = "coffee.crema.core.De1_ffiKt"

private val bindings: Class<*> by lazy { Class.forName(BINDINGS_CLASS) }

/** The UniFFI function that answers `fn`: `save_load_plan` → `saveLoadPlanJson`. */
private fun bridgeName(fn: String): String = Regex("_([a-z0-9])").replace(fn) { it.groupValues[1].uppercase() } + "Json"

/**
 * The real UniFFI binding for `fn`, found by name on [BINDINGS_CLASS]: no list
 * to keep in step with the vector files. It only hands the JSON to the core's
 * bridge and back, rethrowing the binding's own error.
 */
private val conformanceDispatch: Dispatch = dispatch@{ fn ->
    if (!Regex("[a-z][a-z0-9_]*").matches(fn)) return@dispatch null
    if (fn in recipeFns) return@dispatch { input: String -> invokeBinding(recipeCall, fn, input) }
    val method = runCatching { bindings.getMethod(bridgeName(fn), String::class.java) }.getOrNull()
        ?.takeIf { Modifier.isStatic(it.modifiers) && it.returnType == String::class.java }
        ?: return@dispatch null
    return@dispatch { input: String -> invokeBinding(method, input) }
}

/** Call a static binding, rethrowing the binding's own error. */
private fun invokeBinding(method: java.lang.reflect.Method, vararg args: String): String =
    try {
        method.invoke(null, *args) as String
    } catch (e: InvocationTargetException) {
        throw e.targetException
    }

/** The core's one recipe dispatcher, `recipeCall(fn, input)` (recipes-unified §11). */
private val recipeCall by lazy { bindings.getMethod("recipeCall", String::class.java, String::class.java) }

/** The recipe functions the core answers through [recipeCall]: those files go through it, as the app calls them. */
@Suppress("UNCHECKED_CAST")
private val recipeFns: List<String> by lazy { bindings.getMethod("recipeCallFns").invoke(null) as List<String> }

/**
 * The shared conformance suite (#652), Android's runner: every vector file in
 * the vector folders under `core/de1-domain/tests/fixtures/` (each subfolder
 * holding a `{ fn, cases }` file, found as Rust and web find them, #692)
 * replayed through the real FFI
 * bindings on the host-built core. The same files run in Rust
 * (`core/de1-domain/tests/conformance.rs`) and on web
 * (`web/src/lib/core/conformance.vitest.ts`), so a rule can't pass on one
 * shell while the other lacks it.
 *
 * - Each file's `fn` is answered by the real UniFFI function of the same
 *   name, `{camelFn}Json` (`save_load_plan` → `saveLoadPlanJson`), looked up
 *   by reflection: there is no list here to edit when a rule is added. A
 *   recipe function the core lists in `recipeCallFns()` goes through
 *   `recipeCall`.
 * - A file whose `fn` has no such binding fails, naming the file and the
 *   function: adding a vector file makes every shell export it.
 * - An empty folder, or a file with no cases, fails too.
 * - Cases compare whole JSON values: field order aside, numbers exactly.
 *
 * Adding a rule: see "Adding a rule" in `core/de1-domain/tests/conformance.rs`.
 */
class ConformanceTest {
    private val fixtures = File("../../core/de1-domain/tests/fixtures")

    /** A vector file: a JSON object with `fn` and `cases`. */
    private fun isVectorFile(file: File): Boolean = runCatching {
        val v = json.parseToJsonElement(file.readText())
        v is JsonObject && "fn" in v && "cases" in v
    }.getOrDefault(false)

    /**
     * The vector folders: the subfolders of [root] holding a vector file,
     * sorted by name, found the same way by all three runners and `build.rs`
     * (#692), so a new folder is replayed everywhere and no runner keeps a list.
     */
    private fun vectorFolders(root: File): List<String> =
        root.listFiles { f -> f.isDirectory }.orEmpty()
            .filter { d -> d.listFiles { f -> f.isFile && f.name.endsWith(".json") }.orEmpty().any(::isVectorFile) }
            .map { it.name }
            .sorted()

    @Test
    fun `replays every vector file through the FFI core`() {
        val folders = vectorFolders(fixtures)
        assertTrue("conformance" in folders, folders.toString())
        for (folder in folders) {
            assertTrue(replay(File(fixtures, folder), conformanceDispatch) > 0, folder)
        }
    }

    @Test
    fun `finds and replays a new folder with one vector, and other fixtures are no folder`() {
        val root = kotlin.io.path.createTempDirectory("crema-conformance-root").toFile()
        try {
            val vector = """{"fn":"profile_load_verdict","cases":[{"name":"idle","input":{"lock":{"shotRunning":false,"guidedBrewRunning":false}},"expected":{"load":true,"message":null}}]}"""
            for (d in listOf("conformance", "later", "shots")) File(root, d).mkdirs()
            File(root, "conformance/profile_load_verdict.json").writeText(vector)
            File(root, "later/any_name.json").writeText(vector)
            File(root, "shots/shot.json").writeText("""{"id":"shot:1"}""")
            assertEquals(listOf("conformance", "later"), vectorFolders(root))
            assertEquals(1, replay(File(root, "later"), conformanceDispatch))
            File(root, "later/notes.json").writeText("""{"id":"x"}""")
            val e = assertFailsWith<AssertionError> { replay(File(root, "later"), conformanceDispatch) }
            assertTrue(e.message!!.contains("notes.json: not a vector file"), e.message)
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun `fails on a file whose fn is not dispatched`() {
        val dir = scratch("no_such_fn.json" to """{"fn":"no_such_fn","cases":[{"name":"x","input":{},"expected":{}}]}""")
        val e = assertFailsWith<AssertionError> { replay(dir, conformanceDispatch) }
        assertTrue(e.message!!.contains("no_such_fn.json: fn `no_such_fn` is not dispatched"), e.message)
    }

    @Test
    fun `names a binding that went missing`() {
        val dir = File(fixtures, "conformance")
        val fns = dir.listFiles { f -> f.isFile && f.name.endsWith(".json") }.orEmpty()
            .map { json.parseToJsonElement(it.readText()).jsonObject.getValue("fn").jsonPrimitive.content }
        assertTrue(fns.isNotEmpty())
        for (fn in fns) {
            val without: Dispatch = { f -> if (f == fn) null else conformanceDispatch(f) }
            val e = assertFailsWith<AssertionError> { replay(dir, without) }
            assertTrue(e.message!!.contains("$fn.json: fn `$fn` is not dispatched"), e.message)
        }
    }

    @Test
    fun `fails on an empty folder, a missing one, or a file with no cases`() {
        val empty = scratch()
        assertTrue(assertFailsWith<AssertionError> { replay(empty, conformanceDispatch) }.message!!.contains("no vector files"))
        assertFailsWith<AssertionError> { replay(File(empty, "missing"), conformanceDispatch) }
        val noCases = scratch("save_load_plan.json" to """{"fn":"save_load_plan","cases":[]}""")
        val e = assertFailsWith<AssertionError> { replay(noCases, conformanceDispatch) }
        assertTrue(e.message!!.contains("save_load_plan.json: no cases"), e.message)
    }

    @Test
    fun `reports a wrong answer`() {
        val dir = scratch(
            "profile_load_verdict.json" to
                """{"fn":"profile_load_verdict","cases":[{"name":"shot","input":{"lock":{"shotRunning":true,"guidedBrewRunning":false}},"expected":{"load":true,"message":null}}]}""",
        )
        val e = assertFailsWith<AssertionError> { replay(dir, conformanceDispatch) }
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
    private fun replay(dir: File, dispatch: Dispatch): Int {
        val files = dir.listFiles { f -> f.isFile && f.name.endsWith(".json") }
            ?.sortedBy { it.name }
            ?: throw AssertionError("${dir.path}: not a folder")
        if (files.isEmpty()) throw AssertionError("${dir.path}: no vector files")
        val failures = mutableListOf<String>()
        var ran = 0
        for (file in files) {
            if (!isVectorFile(file)) {
                failures += "${file.path}: not a vector file"
                continue
            }
            val vectors = json.parseToJsonElement(file.readText()).jsonObject
            val fn = vectors.getValue("fn").jsonPrimitive.content
            val call = dispatch(fn)
            if (call == null) {
                failures += "${file.path}: fn `$fn` is not dispatched (no binding `${bridgeName(fn)}` in $BINDINGS_CLASS)"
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
