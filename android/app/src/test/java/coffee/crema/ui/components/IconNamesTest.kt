package coffee.crema.ui.components

import org.junit.Test
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * [PhIcon] draws a question mark for a name it doesn't know, so a missed name
 * only shows on screen. This reads the names from the source (as the web's
 * `icon-names.vitest.ts` does): the first argument of the calls that take an
 * icon, and every `icon = …`.
 */
class IconNamesTest {
    private val call = Regex("""\b(?:PhIcon|OverflowItem|SheetItem)\(|\b\w*[iI]con\s*(?::\s*String\??\s*)?=\s*""")
    private val literal = Regex(""""([a-z][a-z0-9-]*)"""")

    /** Values compared with, not drawn: `chip.id == "pinned"`. */
    private val compared = Regex("""[!=]=\s*"[^"]*"""")

    /** The expression at the start of [text], up to its comma or closing bracket on that line. */
    private fun argument(text: String): String {
        var depth = 0
        return text.takeWhile { c ->
            if (c in "([{") depth++
            if (c in ")]}") depth--
            c != '\n' && depth >= 0 && !(c == ',' && depth == 0)
        }
    }

    private fun namesIn(source: String): List<String> = call.findAll(source).flatMap { m ->
        literal.findAll(argument(source.substring(m.range.last + 1)).replace(compared, "")).map { it.groupValues[1] }
    }.toList()

    @Test fun `every icon the app names exists`() {
        val root = listOf("src/main/java", "app/src/main/java").map(::File).first { it.isDirectory }
        val used = root.walk().filter { it.extension == "kt" }
            .flatMap { f -> namesIn(f.readText()).map { it to f.name } }.groupBy({ it.first }, { it.second })
        for (name in listOf("coffee", "archive-box", "push-pin-fill", "tag")) assertNotNull(used[name], "reads $name")
        assertTrue(used.size > 60, "${used.size} names")
        assertEquals(emptyMap(), used.filterKeys { phIconVector(it) == null }.mapValues { it.value.toSet() })
    }
}
