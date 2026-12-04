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
    private val PLACEHOLDER = Regex("""\{(name|date):([^}]*)\}""")

    /**
     * Fill a core text's `{name:ID}` and `{date:MS}` placeholders in one
     * pass, so a filled-in name (an imported profile's title) is never read
     * as a placeholder again. A malformed date keeps its raw token; nothing
     * throws.
     */
    fun fill(text: String, nameOf: (String) -> String): String =
        PLACEHOLDER.replace(text) { m ->
            val (kind, arg) = m.destructured
            if (kind == "name") {
                nameOf(arg)
            } else {
                arg.takeIf { a -> a.all(Char::isDigit) }?.toLongOrNull()
                    ?.let { ms -> SimpleDateFormat("d MMM", Locale.UK).format(Date(ms)) }
                    ?: m.value
            }
        }

    /** Thousandths as `×1.12` for a number the shell shows by itself (a
     *  value, the read-back), `× —` when unknown. */
    fun times(milli: UInt?): String {
        if (milli == null || milli == 0u) return "\u00d7 \u2014"
        val hundredths = (milli.toInt() + 5) / 10
        return "\u00d7${hundredths / 100}.${(hundredths % 100).toString().padStart(2, '0')}"
    }
}
