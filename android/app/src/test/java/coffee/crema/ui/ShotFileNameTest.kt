package coffee.crema.ui

import org.junit.Test
import java.util.Calendar
import java.util.TimeZone
import kotlin.test.assertEquals

/**
 * One shot's download is a community-v2 `.shot.json` on every layout (#625),
 * named as web names it (`shotFilename`): the shot's local time.
 */
class ShotFileNameTest {
    @Test
    fun `named by the shot's local time, as web names it`() {
        val tz = TimeZone.getDefault()
        try {
            TimeZone.setDefault(TimeZone.getTimeZone("America/Los_Angeles"))
            val at = Calendar.getInstance().apply { clear(); set(2026, Calendar.DECEMBER, 5, 9, 7, 3) }.timeInMillis
            assertEquals("20261205T090703.shot.json", shotFileName(at))
        } finally {
            TimeZone.setDefault(tz)
        }
    }
}
