package coffee.crema.ui.brewlog

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Which presses on Brew's recipe buttons count (recipe-brew-page.md section 4). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = android.app.Application::class)
class PressGuardTest {
    @get:Rule val compose = createComposeRule()
    private var now = 50_000L
    private val guard = PressGuard { now }

    /** A press [holds] ms long whose click lands on what stands there as it ends. */
    private fun press(starts: Boolean, holds: Long = 40): Boolean {
        guard.pressBegan(FINGER)
        now += holds
        return lift(starts)
    }

    private fun lift(starts: Boolean, finger: Any = FINGER, place: String = "big"): Boolean {
        guard.pressLifts(finger)
        return guard.takes(place, starts).also { guard.pressEnded(finger) }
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
        guard.pressBegan(FINGER)
        now += 200
        guard.shows("big", "start shot")
        now += 3_000
        assertFalse(lift(starts = true), "it began on Next")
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

    @Test fun `a second finger can't start the DE1 while the first still holds Next`() {
        for ((after, counts) in listOf(START_AFTER_MS - 1 to false, START_AFTER_MS to true)) {
            guard.shows("big", "next at $now")
            guard.pressBegan("first")
            now += 200
            guard.shows("big", "start at $now")
            now += 5_000
            guard.pressBegan("second")
            assertFalse(lift(starts = true, finger = "second"), "the first is still down")
            now += 5_000
            guard.pressLifts("first")
            guard.pressEnded("first")
            now += after
            assertEquals(counts, press(starts = true, holds = 0), "$after ms after the first lifted")
            now += 5_000
        }
    }

    @Test fun `another finger's release says nothing about a press`() {
        guard.shows("big", "next 1")
        guard.pressBegan("palm")
        now += 5_000
        guard.pressBegan(FINGER)
        now += 100
        assertTrue(lift(starts = false))
        now += 5_000
        guard.pressBegan(FINGER)
        guard.shows("big", "next 2")
        guard.pressLifts("palm")
        guard.pressEnded("palm")
        now += 5_000
        assertFalse(lift(starts = false), "it began on the step before")
    }

    @Test fun `a double tap on Pause doesn't end the drink`() {
        assertTrue(press(starts = false))
        now += 120
        guard.pressBegan(FINGER)
        now += 40
        assertFalse(lift(starts = false, place = "small"), "End stands where Pause was")
        now += 400
        guard.pressBegan(FINGER)
        assertTrue(lift(starts = false, place = "small"))
    }

    /** Next above, Stop below, each in its own watched area, as the small actions and the foot are. */
    @Test fun `real fingers are told apart, and a Stop goes at once`() {
        var big by mutableStateOf("next")
        val did = mutableListOf<String>()
        compose.setContent {
            Column {
                Row(Modifier.watchPresses(guard)) {
                    guard.Shows("big", big)
                    key(big) { Box(Modifier.size(80.dp).testTag("big").clickable { if (guard.takes("big", starts = big == "start")) did += big }) }
                }
                Row(Modifier.watchPresses(guard)) { Box(Modifier.size(80.dp).testTag("stop").clickable { did += "stop" }) }
            }
        }
        val at = { tag: String -> compose.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot.center }
        val (top, below) = at("big") to at("stop")
        // One holds Next; Start takes its place; another taps Start.
        compose.onRoot().performTouchInput { down(0, top) }
        now += 100
        compose.runOnIdle { big = "start" }
        compose.waitForIdle()
        now += 3_000
        compose.onRoot().performTouchInput { down(1, top); up(1) }
        assertEquals(emptyList(), did)
        compose.onRoot().performTouchInput { down(2, below); up(2) }
        assertEquals(listOf("stop"), did, "Stop never waits")
        // Lifting the first starts nothing, nor does a tap within a second of it.
        compose.onRoot().performTouchInput { up(0) }
        now += 900
        compose.onRoot().performTouchInput { down(top); up() }
        assertEquals(listOf("stop"), did)
        now += 1_000
        compose.onRoot().performTouchInput { down(top); up() }
        assertEquals(listOf("stop", "start"), did)
        // A Stop held while another finger comes and goes still goes.
        compose.onRoot().performTouchInput { down(0, below); down(1, top); up(1); up(0) }
        assertEquals("stop", did.last())
    }

    private companion object {
        const val FINGER = "finger"
    }
}
