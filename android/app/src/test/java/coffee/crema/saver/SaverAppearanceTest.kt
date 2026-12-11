package coffee.crema.saver

import org.junit.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class SaverAppearanceTest {
    @Test fun `night spans midnight and ends at six`() {
        assertFalse(dimSaverClock(1260, 0))
        assertTrue(dimSaverClock(1320, 0))
        assertTrue(dimSaverClock(0, 0))
        assertTrue(dimSaverClock(300, 0))
        assertFalse(dimSaverClock(360, 0))
    }
    @Test fun `long idle is independent of night and measured from activity`() {
        assertFalse(dimSaverClock(1380, 7_199_999, nightEnabled = false))
        assertTrue(dimSaverClock(720, 7_200_000, nightEnabled = false))
        assertTrue(dimSaverClock(720, 0, 11 * 60, 13 * 60))
        assertFalse(dimSaverClock(780, 0, 11 * 60, 13 * 60))
    }
    @Test fun `opposite corners alternate every thirty minutes`() {
        assertFalse(oppositeSaverCorner(1_799_999))
        assertTrue(oppositeSaverCorner(1_800_000))
        assertFalse(oppositeSaverCorner(3_600_000))
    }
}
