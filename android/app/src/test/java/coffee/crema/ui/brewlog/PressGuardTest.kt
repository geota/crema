package coffee.crema.ui.brewlog

import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Which presses on Brew's recipe buttons count (recipe-brew-page.md section 4). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = android.app.Application::class)
class PressGuardTest {
    private var now = 50_000L
    private val guard = PressGuard { now }

    /** A press [holds] ms long whose click lands on what stands there as it ends. */
    private fun press(starts: Boolean, holds: Long = 40): Boolean {
        guard.pressBegan()
        now += holds
        return guard.takes("big", starts).also { guard.pressEnded() }
    }

    @Test fun `a second tap meant for Next never starts the DE1`() {
        guard.shows("big", "next 1")
        now += 5_000
        assertTrue(press(starts = false))
        guard.shows("big", "start shot")
        for (wait in listOf(100L, 400L, 300L)) { now += wait; assertFalse(press(starts = true), "$wait later") }
        now += 1_000
        assertTrue(press(starts = true))
    }

    @Test fun `a double tap on Next leaves one step, not two`() {
        guard.shows("big", "next 1")
        assertTrue(press(starts = false))
        guard.shows("big", "next 2")
        now += 120
        assertFalse(press(starts = false))
        now += 400
        assertTrue(press(starts = false))
    }

    @Test fun `a press held while Start takes Next's place counts from its end`() {
        guard.shows("big", "next 1")
        now += 5_000
        guard.pressBegan()
        now += 200
        guard.shows("big", "start shot")
        now += 3_000
        assertFalse(guard.takes("big", starts = true), "it began on Next")
        guard.pressEnded()
        now += 900
        assertFalse(press(starts = true))
        now += 1_100
        assertTrue(press(starts = true))
    }

    @Test fun `the first Start, and one that only changed recipe, take a tap at once`() {
        guard.shows("big", "start a", PressGuard.Kind.Rest)
        assertTrue(press(starts = true))
        now += 400
        guard.shows("big", "start b", PressGuard.Kind.Rest)
        assertTrue(press(starts = true))
    }

    @Test fun `Coffee waits only in a recipe button's place`() {
        guard.shows("big", "coffee", PressGuard.Kind.Other)
        guard.shows("big", "stop", PressGuard.Kind.Other)
        guard.shows("big", "coffee", PressGuard.Kind.Other)
        assertTrue(press(starts = true))
        guard.shows("big", "next 1")
        now += 5_000
        guard.shows("big", "coffee", PressGuard.Kind.Other)
        now += 400
        assertFalse(press(starts = true))
    }

    @Test fun `a keyboard's or TalkBack's click has no press, and is judged as one now`() {
        guard.shows("big", "next 1")
        now += 5_000
        assertTrue(guard.takes("big", starts = false))
        guard.shows("big", "start shot")
        now += 700
        assertFalse(guard.takes("big", starts = true))
        now += 1_000
        assertTrue(guard.takes("big", starts = true))
    }
}
