package coffee.crema.ui.components

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.test.swipeUp
import androidx.lifecycle.ViewModelStore
import coffee.crema.ui.VmHarness
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals

/**
 * The screensaver's input (owner report: leaving the app from the saver woke
 * the DE1): only a tap dismisses it. A swipe over it (a home or back gesture
 * the app still sees), a cancelled press (one the system takes for its own
 * gesture) and Back never do: Back leaves the app instead.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SaverOverlayInputTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private var woke = 0
    private var leaves = 0

    /** The real overlay over a real view model. */
    private fun saver() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        compose.setContent {
            val ui by vm.ui.collectAsState()
            CremaTheme {
                Box(Modifier.fillMaxSize().testTag("saver-host")) {
                    SaverOverlay(
                        controller = vm.saver,
                        ui = ui,
                        tankDepth = vm.saverTankDepth,
                        lastActivity = vm.displayLastActivity,
                        window = compose.activity.window,
                        onWake = { woke++ },
                        onLeave = { leaves++ },
                    )
                }
            }
        }
        compose.waitForIdle()
    }

    @Test fun `a tap dismisses the saver`() {
        saver()
        compose.onNodeWithTag("saver-host").performTouchInput { click(center) }
        compose.waitForIdle()
        assertEquals(1, woke)
    }

    @Test fun `TalkBack's click dismisses it too`() {
        saver()
        compose.onNodeWithTag("saver-host").performClick()
        compose.waitForIdle()
        assertEquals(1, woke)
    }

    @Test fun `a swipe over the saver is not a tap`() {
        saver()
        val host = compose.onNodeWithTag("saver-host")
        // The home gesture's swipe up, a back swipe from either edge, a short drag.
        host.performTouchInput { swipeUp(startY = bottom - 1f, endY = centerY) }
        host.performTouchInput { swipeRight(startX = left + 1f, endX = centerX) }
        host.performTouchInput { swipeLeft(startX = right - 1f, endX = centerX) }
        host.performTouchInput { down(center); moveBy(androidx.compose.ui.geometry.Offset(0f, 200f)); up() }
        compose.waitForIdle()
        assertEquals(0, woke)
    }

    @Test fun `a press the system takes (cancelled) is not a tap`() {
        saver()
        compose.onNodeWithTag("saver-host").performTouchInput { down(center); cancel() }
        compose.waitForIdle()
        assertEquals(0, woke)
    }

    @Test fun `Back leaves the app and never dismisses the saver`() {
        saver()
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertEquals(1, leaves)
        assertEquals(0, woke)
    }
}
