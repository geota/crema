package coffee.crema.ui

import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Flow calibration's words come from the core (#674: `FlowCalView.copy` and
 * each profile's `copy`), so both shells read the same text. The core knows
 * neither profile names nor the time zone, so its texts may hold `{name:ID}`
 * and `{date:MS}`; [fill] puts those in.
 */
object FlowCalText {
    private val NAME = Regex("""\{name:([^}]*)\}""")
    private val DATE = Regex("""\{date:(\d+)\}""")

    /** Fill a core text's `{name:ID}` and `{date:MS}` placeholders. */
    fun fill(text: String, nameOf: (String) -> String): String =
        DATE.replace(NAME.replace(text) { nameOf(it.groupValues[1]) }) {
            SimpleDateFormat("d MMM", Locale.UK).format(Date(it.groupValues[1].toLong()))
        }

    /** Thousandths as `×1.12` for a number the shell shows by itself (a
     *  value, the read-back), `× —` when unknown. */
    fun times(milli: UInt?): String {
        if (milli == null || milli == 0u) return "\u00d7 \u2014"
        val hundredths = (milli.toInt() + 5) / 10
        return "\u00d7${hundredths / 100}.${(hundredths % 100).toString().padStart(2, '0')}"
    }
}
