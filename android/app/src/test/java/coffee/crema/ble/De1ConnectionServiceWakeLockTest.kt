package coffee.crema.ble

import android.app.Application
import android.os.Looper
import android.os.SystemClock
import androidx.test.core.app.ApplicationProvider
import coffee.crema.headless.WindowView
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowPowerManager
import java.time.Duration
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class De1ConnectionServiceWakeLockTest {
    @Test
    fun `a timed hold ends at its deadline and an updated notification cannot renew it`() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val previousStart = De1ConnectionService.goForeground
        val previousForeground = De1ConnectionService.onForeground
        val end = SystemClock.elapsedRealtime() + 2_000L
        val mode = ServiceMode(wakeLock = WakeHold.Until(end))
        De1ConnectionService.wanted = true
        De1ConnectionService.mode = mode
        De1ConnectionService.goForeground = { _, _, _ -> }
        De1ConnectionService.onForeground = null
        val service = Robolectric.buildService(De1ConnectionService::class.java).create()
        try {
            service.startCommand(0, 1)
            val lock = assertNotNull(ShadowPowerManager.getLatestWakeLock())
            assertTrue(lock.isHeld)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1_000))
            // Even when a notification update repeats the same deadline, its
            // remaining hold is only one second, not another whole minute.
            val updated = mode.copy(window = WindowView(1, "Ready", "Ready", false))
            De1ConnectionService.update(app, updated)
            assertTrue(lock.isHeld)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1_001))
            assertFalse(lock.isHeld, "the original absolute deadline passed")
            // A late title update must not reacquire the expired hold.
            De1ConnectionService.update(app, updated.copy(window = updated.window!!.copy(text = "Still ready")))
            assertFalse(lock.isHeld, "an expired timed hold stays expired")
        } finally {
            service.destroy()
            De1ConnectionService.wanted = false
            De1ConnectionService.mode = ServiceMode()
            De1ConnectionService.goForeground = previousStart
            De1ConnectionService.onForeground = previousForeground
        }
    }
}
