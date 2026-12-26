package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertContains
import kotlin.test.assertFailsWith

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class VmHarnessLoadTest {
    private val store = ViewModelStore()

    @After
    fun tearDown() = VmHarness.end(store)

    /** The long wait for a load doesn't hide one that hangs: it fails, and says what it waits for. */
    @Test
    fun `a load that never ends fails and names its parts`() {
        VmHarness.holdingStartupLoad { release ->
            val vm = VmHarness.build(store)
            val e = assertFailsWith<IllegalStateException> { VmHarness.awaitStartupLoaded(vm, timeoutMs = 500) }
            assertContains(e.message.orEmpty(), "still waits for [startup, history, recipe route]")
            release.complete(Unit)
            VmHarness.awaitStartupLoaded(vm)
        }
    }
}
