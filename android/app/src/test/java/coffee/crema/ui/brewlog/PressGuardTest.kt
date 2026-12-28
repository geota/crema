package coffee.crema.ui.brewlog

import android.view.KeyEvent
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performKeyPress
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.dp
import coffee.crema.ui.brewlog.PressGuard.Control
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

    /** What the big button shows. */
    private var big by mutableStateOf(next(1))

    private fun shows(control: Control, kind: PressGuard.Kind = PressGuard.Kind.Run) {
        big = control
        guard.shows("big", control.id, kind)
    }

    /** A press [holds] ms long on what stands there. */
    private fun press(holds: Long = 40): Boolean {
        guard.pressBegan(FINGER, "big", big)
        now += holds
        return lift()
    }

    private fun lift(finger: Any = FINGER): Boolean {
        guard.pressLifts(finger)
        return guard.takes("big", big).also { guard.pressEnded(finger) }
    }

    @Test fun `a press begun before a sheet over it had closed for a while starts nothing`() {
        shows(START)
        now += 5_000
        guard.uncovered()
        now += 500
        assertFalse(press())
        now += 1_000
        assertTrue(press())
    }

    @Test fun `a second tap meant for Next never starts the DE1`() {
        shows(next(1))
        now += 5_000
        assertTrue(press())
        shows(START)
        for (wait in listOf(100L, 400L, 300L)) { now += wait; assertFalse(press(), "$wait later") }
        now += 1_000
        assertTrue(press())
    }

    @Test fun `anything but the same button again is moving on`() {
        shows(START)
        now += 5_000
        assertTrue(press())
        val asked = guard.taps
        guard.pressBegan(FINGER, "big", big)
        guard.touched(FINGER)
        assertEquals(asked, guard.taps, "the same button")
        guard.pressEnded(FINGER)
        guard.touched(FINGER)
        assertEquals(asked + 1, guard.taps, "the page")
        guard.pressBegan(FINGER, "big", big)
        guard.touched(FINGER)
        assertEquals(asked + 2, guard.taps, "that button after the page")
    }

    @Test fun `a double tap on Next leaves one step, not two`() {
        shows(next(1))
        assertTrue(press())
        shows(next(2))
        now += 120
        assertFalse(press())
        now += 400
        assertTrue(press())
    }

    @Test fun `a double tap on Start leaves the first step alone`() {
        shows(Control("start a", starts = true), PressGuard.Kind.Rest)
        assertTrue(press())
        shows(next(1))
        now += 120
        assertFalse(press())
        now += 400
        assertTrue(press())
    }

    @Test fun `the first Start, and one that only changed recipe, take a tap at once`() {
        shows(Control("start a", starts = true), PressGuard.Kind.Rest)
        assertTrue(press())
        now += 400
        shows(Control("start b", starts = true), PressGuard.Kind.Rest)
        assertTrue(press())
    }

    @Test fun `Coffee waits only in a recipe button's place`() {
        val coffee = Control("coffee", starts = true)
        for (c in listOf(coffee, Control("stop"), coffee)) shows(c, PressGuard.Kind.Other)
        assertTrue(press())
        shows(next(1))
        now += 5_000
        shows(coffee, PressGuard.Kind.Other)
        now += 400
        assertFalse(press())
    }

    @Test fun `another finger's release says nothing about a press`() {
        shows(next(1))
        guard.pressBegan("palm", "elsewhere", Control("pause"))
        now += 5_000
        assertTrue(press())
        now += 5_000
        guard.pressBegan(FINGER, "big", big)
        shows(next(2))
        guard.pressLifts("palm")
        guard.pressEnded("palm")
        now += 5_000
        assertFalse(lift(), "it began on the step before")
    }

    @Test fun `End takes no press within a double tap of the last action, or of the row changing under it`() {
        val end = Control("end", ends = true)
        assertTrue(guard.takes("pause", Control("pause", hand = true)))
        guard.row(listOf("pause", "end"))
        for (moved in listOf(false, true)) {
            now += 5_000
            if (moved) guard.row(listOf("back", "end")) else assertTrue(guard.takes("next", next(1)))
            now += 299
            assertFalse(guard.takes("end", end), "$moved")
            now += 1
            assertTrue(guard.takes("end", end), "$moved")
        }
    }

    // ── Real fingers and keys ──

    private val did = mutableListOf<String>()
    private lateinit var input: InputModeManager

    /** The page: the big button, the small row's one button beside it, and Stop. Another control is another button. */
    private fun page() {
        compose.setContent {
            input = LocalInputModeManager.current
            Column(Modifier.watchPresses(guard)) {
                guard.Shows("big", big.id)
                key(big.id) { Button("big", big) }
                key(small.id) { small.takeIf { it.id != "none" }?.let { Button("small", it) } }
                Row { Box(Modifier.size(80.dp).testTag("stop").pressOf(guard, "stop", STOP).clickable { did += "stop" }) }
            }
        }
        compose.waitForIdle()
    }

    private var small by mutableStateOf(PAUSE)

    @androidx.compose.runtime.Composable
    private fun Button(place: String, control: Control) =
        Box(Modifier.size(80.dp).testTag(place).pressOf(guard, place, control).clickable { if (guard.takes(place, control)) did += "${control.id}" })

    private fun at(tag: String) = compose.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot.center

    private fun becomes(control: Control) {
        compose.runOnIdle { big = control }
        compose.waitForIdle()
    }

    private fun touch(tag: String, holds: Long = 0) {
        val spot = at(tag)
        compose.onRoot().performTouchInput { down(9, spot) }
        now += holds
        compose.onRoot().performTouchInput { up(9) }
    }

    @Test fun `a finger's press counts by when it began, a second after the start appeared`() {
        page()
        for ((after, counts) in listOf(START_AFTER_MS - 1 to false, START_AFTER_MS to true)) {
            did.clear()
            becomes(next(now.toInt()))
            becomes(Control("start $now", starts = true))
            now += after
            touch("big", holds = 5_000)
            assertEquals(counts, did.isNotEmpty(), "begun $after ms after")
        }
    }

    @Test fun `a finger held on another control keeps a start back until a second after it lifts`() {
        page()
        for ((after, counts) in listOf(START_AFTER_MS - 1 to false, START_AFTER_MS to true)) {
            did.clear()
            compose.runOnIdle { big = next(now.toInt()); small = PAUSE }
            compose.waitForIdle()
            val spot = at("small")
            compose.onRoot().performTouchInput { down(0, spot) }
            now += 200
            // The step moves on by itself: Pause goes, under the finger.
            compose.runOnIdle { big = Control("start $now", starts = true); small = Control("none") }
            compose.waitForIdle()
            now += 5_000
            touch("big")
            assertEquals(emptyList(), did, "the first is still down")
            touch("stop")
            assertEquals(listOf("stop"), did, "Stop never waits")
            compose.onRoot().performTouchInput { up(0) }
            assertEquals(listOf("stop"), did, "nor does lifting it do anything")
            now += after
            touch("big")
            assertEquals(counts, did.size == 2, "$after ms after the first lifted")
        }
    }

    @Test fun `a Stop held while another finger comes and goes still goes`() {
        page()
        val (top, below) = at("big") to at("stop")
        compose.onRoot().performTouchInput { down(0, below); down(1, top); up(1); up(0) }
        assertEquals(listOf("next 1", "stop"), did)
    }

    @Test fun `a finger whose release never came is up once another comes down alone`() {
        page()
        becomes(next(2))
        guard.pressBegan("lost", "small", PAUSE)
        now += 200
        becomes(START)
        now += 5_000
        touch("big")
        assertEquals(emptyList(), did, "a second from the end of the lost one")
        now += START_AFTER_MS
        touch("big")
        assertEquals(listOf("start"), did)
    }

    /** [tag] has the keyboard. */
    private fun focus(tag: String) {
        compose.runOnIdle { @OptIn(ExperimentalComposeUiApi::class) input.requestInputMode(InputMode.Keyboard) }
        compose.onNodeWithTag(tag).requestFocus()
        compose.waitForIdle()
    }

    private fun key(tag: String, action: Int, code: Int = KeyEvent.KEYCODE_ENTER, repeat: Int = 0, flags: Int = 0) {
        compose.onNodeWithTag(tag).performKeyPress(androidx.compose.ui.input.key.KeyEvent(KeyEvent(now, now, action, code, repeat, 0, 0, 0, flags)))
    }

    @Test fun `a held key counts by when it went down, whatever its repeats`() {
        page()
        for (code in listOf(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_DPAD_CENTER)) {
            for ((after, counts) in listOf(START_AFTER_MS - 1 to false, START_AFTER_MS to true)) {
                did.clear()
                becomes(next(now.toInt()))
                becomes(Control("start $now", starts = true))
                focus("big")
                now += after
                key("big", KeyEvent.ACTION_DOWN, code)
                repeat(3) { now += 500; key("big", KeyEvent.ACTION_DOWN, code, repeat = it + 1) }
                key("big", KeyEvent.ACTION_UP, code)
                compose.waitForIdle()
                assertEquals(if (counts) 1 else 0, did.size, "key $code down $after ms after")
            }
        }
    }

    @Test fun `a key pressed on another button does nothing where it lifts`() {
        page()
        focus("big")
        key("big", KeyEvent.ACTION_DOWN)
        now += 200
        becomes(START)
        now += 5_000
        focus("big")
        key("big", KeyEvent.ACTION_DOWN, repeat = 9)
        key("big", KeyEvent.ACTION_UP)
        compose.waitForIdle()
        assertEquals(emptyList(), did)
        now += START_AFTER_MS
        key("big", KeyEvent.ACTION_DOWN)
        key("big", KeyEvent.ACTION_UP)
        assertEquals(listOf("start"), did)
    }

    @Test fun `a canceled key does nothing, and the next press counts`() {
        page()
        becomes(START)
        now += START_AFTER_MS
        for (tag in listOf("big", "stop")) {
            focus(tag)
            key(tag, KeyEvent.ACTION_DOWN)
            key(tag, KeyEvent.ACTION_UP, flags = KeyEvent.FLAG_CANCELED)
            compose.waitForIdle()
            assertEquals(emptyList(), did, tag)
        }
        for (tag in listOf("big", "stop")) {
            focus(tag)
            key(tag, KeyEvent.ACTION_DOWN)
            key(tag, KeyEvent.ACTION_UP)
            compose.waitForIdle()
        }
        assertEquals(listOf("start", "stop"), did)
    }

    @Test fun `a key held while the focus leaves its button and comes back is no press`() {
        page()
        becomes(START)
        now += START_AFTER_MS
        focus("big")
        key("big", KeyEvent.ACTION_DOWN)
        focus("stop")
        focus("big")
        key("big", KeyEvent.ACTION_UP)
        compose.waitForIdle()
        assertEquals(emptyList(), did)
    }

    @Test fun `TalkBack's click has no press, and is judged as one now`() {
        page()
        val click = { compose.onNodeWithTag("big").performSemanticsAction(SemanticsActions.OnClick); compose.waitForIdle() }
        click()
        assertEquals(listOf("next 1"), did)
        becomes(START)
        now += START_AFTER_MS - 1
        click()
        assertEquals(1, did.size)
        now += 1
        click()
        assertEquals(listOf("next 1", "start"), did)
    }

    private companion object {
        const val FINGER = "finger"
        val START = Control("start", starts = true)
        val STOP = Control("stop")
        val PAUSE = Control("pause", hand = true)
        fun next(n: Int) = Control("next $n", hand = true)
    }
}
