package coffee.crema

import java.io.File
import kotlin.test.assertTrue
import kotlin.test.fail
import org.junit.Test

/**
 * No fixed sleeps in the unit tests: a test waits for the state it means
 * (`VmHarness.idleUntil`, [waitUntil], a latch or a job), never a fixed time,
 * which is too short on a loaded machine and turns into a flaky test.
 *
 * A sleep that is the point (real time passing on purpose, a poll interval
 * inside a wait helper, a slow fake) says so with `sleep-ok: <why>` on its
 * line or the line above.
 */
class NoFixedSleepsTest {
    private val sleep = Regex("""\b(Thread|SystemClock)\.sleep\(""")
    private val allowed = Regex("""sleep-ok:\s*\S""")

    @Test fun `no test waits a fixed time unless it says why`() {
        val root = listOf("src/test/java", "app/src/test/java").map(::File).firstOrNull { it.isDirectory }
            ?: fail("Can't find the unit tests from ${File(".").absolutePath}")
        val found = root.walkTopDown().filter { it.isFile && it.extension in setOf("kt", "java") && it.name != "NoFixedSleepsTest.kt" }
            .flatMap { f ->
                val lines = f.readLines()
                lines.indices.filter { i ->
                    val code = lines[i].trimStart()
                    !code.startsWith("//") && !code.startsWith("*") && sleep.containsMatchIn(code) &&
                        !allowed.containsMatchIn(lines[i]) && !(i > 0 && allowed.containsMatchIn(lines[i - 1]))
                }.map { "${f.relativeTo(root).invariantSeparatorsPath}:${it + 1}: ${lines[it].trim()}" }
            }.toList()
        assertTrue(found.isEmpty(), "Fixed sleeps: wait for the state instead (VmHarness.idleUntil, waitUntil), " +
            "or mark a sleep that is the point with `// sleep-ok: <why>`:\n${found.joinToString("\n")}")
    }
}
