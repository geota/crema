package coffee.crema.mqtt

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import androidx.test.core.app.ApplicationProvider
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

/** A copied broker password leaves the clipboard (#827). */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SecretClipboardTest {
    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val clipboard = app.getSystemService(ClipboardManager::class.java)

    private fun text() = clipboard.primaryClip?.getItemAt(0)?.text?.toString()

    @Test fun `it goes after a minute, not before`() = runTest {
        SecretClipboard(app, backgroundScope).copy("pw-placeholder")
        advanceTimeBy(SecretClipboard.KEEP_MS - 1)
        assertEquals("pw-placeholder", text())
        advanceTimeBy(2)
        assertNull(text())
    }

    @Test fun `behind another app it goes when Crema is back, however long that took`() = runTest {
        val copied = SecretClipboard(app, backgroundScope)
        copied.copy("pw-placeholder")
        // Android shows the clipboard as empty to an app that isn't in front.
        val clip = assertNotNull(clipboard.primaryClip)
        clipboard.clearPrimaryClip()
        advanceTimeBy(3_600_000)
        clipboard.setPrimaryClip(clip)
        runCurrent()
        assertEquals("pw-placeholder", text())
        copied.onFront()
        runCurrent()
        assertNull(text())
    }

    @Test fun `what was copied since stays, and coming back early clears nothing`() = runTest {
        val copied = SecretClipboard(app, backgroundScope)
        copied.copy("pw-placeholder")
        copied.onFront()
        runCurrent()
        assertEquals("pw-placeholder", text())
        clipboard.setPrimaryClip(ClipData.newPlainText("other", "something else"))
        advanceTimeBy(SecretClipboard.KEEP_MS + 1)
        copied.onFront()
        runCurrent()
        assertEquals("something else", text())
    }
}
