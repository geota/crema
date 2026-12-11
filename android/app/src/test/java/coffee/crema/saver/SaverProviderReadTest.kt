package coffee.crema.saver

import android.app.Application
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.test.assertNull
import kotlin.test.assertTrue

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SaverProviderReadTest {
    @Test fun `cancelling a waiting read doesn't wait for a delayed provider to return`() = runTest {
        val started = CountDownLatch(1)
        val returnRead = CountDownLatch(1)
        val finished = CountDownLatch(1)
        try {
            val waiting = async(Dispatchers.IO) {
                SaverProviderRead.read {
                    started.countDown()
                    try {
                        // Model a provider finishing its own IO despite the
                        // caller cancelling the operation.
                        while (returnRead.count != 0L) {
                            try { returnRead.await(5, TimeUnit.SECONDS) }
                            catch (_: InterruptedException) { }
                        }
                        "late response"
                    } finally { finished.countDown() }
                }
            }
            assertTrue(withContext(Dispatchers.IO) { started.await(5, TimeUnit.SECONDS) })
            waiting.cancelAndJoin()
            assertTrue(waiting.isCancelled)
            assertTrue(finished.count == 1L)
        } finally {
            returnRead.countDown()
            assertTrue(withContext(Dispatchers.IO) { finished.await(5, TimeUnit.SECONDS) })
        }
    }

    @Test fun `deadline returns unavailable while delayed read still owns provider worker`() = runTest {
        val started = CountDownLatch(1)
        val returnRead = CountDownLatch(1)
        val finished = CountDownLatch(1)
        try {
            val result = withContext(Dispatchers.IO) {
                SaverProviderRead.read(timeoutMs = 500) {
                    started.countDown()
                    try {
                        while (returnRead.count != 0L) {
                            try { returnRead.await(5, TimeUnit.SECONDS) }
                            catch (_: InterruptedException) { }
                        }
                        "late response"
                    } finally { finished.countDown() }
                }
            }
            assertNull(result)
            assertTrue(started.count == 0L)
            assertTrue(finished.count == 1L)
        } finally {
            returnRead.countDown()
            assertTrue(withContext(Dispatchers.IO) { finished.await(5, TimeUnit.SECONDS) })
        }
    }
}
