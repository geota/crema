package coffee.crema.ui

import coffee.crema.BuildConfig
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.test.fail

/**
 * Only a nightly may try the hot water after a shot on a kind of DE1 that
 * hasn't passed its test on hardware (#864). The core refuses it unless the
 * app says so once, from a fact of the build, which nothing stored can change.
 */
class OnlyNightlyTriesUntestedWaterTest {
    private val app: File = listOf(".", "app").map(::File).firstOrNull { File(it, "src/shipped").isDirectory }
        ?: fail("Can't find the app module from ${File(".").absolutePath}")

    @Test
    fun `this build may not`() {
        assertFalse(BuildConfig.MAY_TRY_UNTESTED_WATER)
    }

    @Test
    fun `the nightly build type alone sets it`() {
        val gradle = File(app, "build.gradle.kts").readText()
        val field = Regex("""buildConfigField\("boolean", "MAY_TRY_UNTESTED_WATER", "(\w+)"\)""")
        assertEquals(listOf("false", "true"), field.findAll(gradle).map { it.groupValues[1] }.toList())
        assertEquals(2, Regex("MAY_TRY_UNTESTED_WATER").findAll(gradle).count(), "set in no other way")
        val on = gradle.indexOf(""""MAY_TRY_UNTESTED_WATER", "true"""")
        assertTrue(gradle.indexOf("create(\"nightly\")") in 0 until on, "after nightly begins")
        assertTrue(on < gradle.indexOf("sourceSets {"), "and before the build types end")
        assertFalse("create(" in gradle.substring(gradle.indexOf("create(\"nightly\")") + 1, on), "in no later build type")
    }

    @Test
    fun `the app tells the core once, only from that fact`() {
        // The generated bindings declare it; the app's own code calls it.
        val calls = File(app, "src").walkTopDown()
            .filter { it.extension == "kt" && "src${File.separator}test" !in it.path }
            .flatMap { f -> f.readLines().filter { "setMayTryUntestedWater(" in it && "fun " !in it }.map { f.name to it.trim() } }
            .toList()
        assertEquals(
            listOf("MainViewModel.kt" to "if (coffee.crema.BuildConfig.MAY_TRY_UNTESTED_WATER) bridge.setMayTryUntestedWater(true)"),
            calls,
        )
    }
}
