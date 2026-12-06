package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.viewModelScope
import coffee.crema.SessionEnd
import coffee.crema.SessionHolder
import coffee.crema.SessionMode
import kotlinx.coroutines.isActive
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotSame
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue

/**
 * The session owner itself (#819, session-holder deep dive §7.1): one
 * [MainViewModel] per process, built on first use, ended only by
 * [SessionHolder.endSession]. A `Quit` runs sleep-on-quit through the VM's
 * teardown; a `HeadlessDone` tears down without it.
 *
 * Sleep-on-quit is observed by installing a counting [QuitSleep] handler after
 * the VM installed its own (the newer registration wins), so `onCleared`'s
 * `QuitSleep.fire()` lands on it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SessionOwnerTest {

    private val holder = SessionHolder(VmHarness.app())
    private var quitFires = 0

    private fun build(mode: SessionMode = SessionMode.Activity): MainViewModel =
        VmHarness.buildWith { holder.session(mode) }.also {
            VmHarness.idle()
            QuitSleep.install { quitFires++; null }
        }

    @After
    fun tearDown() {
        holder.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()
        VmHarness.settleEnded()
        QuitSleep.reset()
    }

    @Test
    fun theSessionIsBuiltOnceAndSharedByEveryCaller() {
        val vm = build()
        assertSame(vm, holder.session(SessionMode.Activity))
        assertSame(vm, holder.session(SessionMode.Headless), "a later caller attaches to the live session")
        assertEquals(SessionMode.Activity, holder.mode, "the first caller's mode holds")
        assertTrue(vm.viewModelScope.isActive)
    }

    @Test
    fun aQuitClearsTheSessionAndRunsSleepOnQuitOnce() {
        val vm = build()
        holder.endSession(SessionEnd.Quit)
        VmHarness.idle()

        assertEquals(1, quitFires, "a quit runs sleep-on-quit once")
        assertFalse(vm.viewModelScope.isActive, "the VM was cleared")
        assertNull(holder.mode)
    }

    @Test
    fun aHeadlessEndClearsTheSessionWithoutSleepOnQuit() {
        val vm = build(SessionMode.Headless)
        assertEquals(SessionMode.Headless, holder.mode)
        holder.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()

        assertEquals(0, quitFires, "nobody quit: no sleep-on-quit")
        assertFalse(vm.viewModelScope.isActive, "the VM was cleared")
        assertNull(holder.mode)
    }

    @Test
    fun endingWithNoLiveSessionDoesNothing() {
        holder.endSession(SessionEnd.Quit)
        holder.endSession(SessionEnd.HeadlessDone)
        assertEquals(0, quitFires)
        assertNull(holder.mode)
    }

    @Test
    fun theNextSessionAfterAnEndIsANewViewModel() {
        // A relaunch right after a swipe, in the same process.
        val first = build()
        holder.endSession(SessionEnd.Quit)
        VmHarness.idle()
        VmHarness.settleEnded()

        val second = build()
        assertNotSame(first, second)
        assertTrue(second.viewModelScope.isActive)
        assertEquals(1, quitFires, "the first session's quit only")
    }
}
