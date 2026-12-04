package coffee.crema.ui

import java.util.Calendar
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * Flow calibration's words come from the core (#674); the shell fills the
 * core's `{name:ID}` and `{date:MS}` placeholders and formats a lone value.
 */
class FlowCalTextTest {
    @Test
    fun fillsTheCoresNameAndDatePlaceholders() {
        val names = mapOf("a" to "D-Flow / Q", "b" to "Filter 3")
        val nameOf = { id: String -> names[id] ?: id }
        assertEquals("D-Flow / Q fixed at \u00d72.00", FlowCalText.fill("{name:a} fixed at \u00d72.00", nameOf))
        assertEquals(
            "D-Flow / Q  \u00d71.00 \u2192 \u00d71.12\nFilter 3  \u00d71.00 \u2192 \u00d70.96",
            FlowCalText.fill("{name:a}  \u00d71.00 \u2192 \u00d71.12\n{name:b}  \u00d71.00 \u2192 \u00d70.96", nameOf),
        )
        val ms = Calendar.getInstance().apply { set(2026, Calendar.NOVEMBER, 21, 12, 0) }.timeInMillis
        assertEquals("Auto \u00b7 \u2191 6 % on 21 Nov", FlowCalText.fill("Auto \u00b7 \u2191 6 % on {date:$ms}", nameOf))
        assertEquals("no placeholders", FlowCalText.fill("no placeholders", nameOf))
    }

    @Test
    fun neverReadsAFilledInTitleAsAPlaceholderAndNeverThrows() {
        val title = "Evil {date:abc} {name:x}"
        assertEquals("Evil {date:abc} {name:x} fixed at \u00d72.00", FlowCalText.fill("{name:a} fixed at \u00d72.00") { title })
        assertEquals("on {date:abc}", FlowCalText.fill("on {date:abc}") { it })
        assertEquals("on {date:99999999999999999999999}", FlowCalText.fill("on {date:99999999999999999999999}") { it })
        assertEquals("a profile", FlowCalText.fill("{name:}") { "a profile" })
    }

    @Test
    fun writesAMultiplierToTwoPlacesRoundedHalfUp() {
        assertEquals("\u00d71.12", FlowCalText.times(1120u))
        assertEquals("\u00d71.01", FlowCalText.times(1005u))
        assertEquals("\u00d7 \u2014", FlowCalText.times(null))
        assertEquals("\u00d7 \u2014", FlowCalText.times(0u))
    }
}
