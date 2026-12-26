package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import org.junit.After
import org.junit.FixMethodOrder
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertContains
import kotlin.test.assertFailsWith

/** One test leaves its ViewModel behind; the next one that builds is told which (the order matters). */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class VmHarnessLeakTest {
    private val store = ViewModelStore()

    @After
    fun tearDown() {
        if (!leaks) VmHarness.end(store)
    }

    private var leaks = false

    @Test
    fun `1 a test clears its store by itself`() {
        leaks = true
        VmHarness.awaitStartupLoaded(VmHarness.build(store))
        store.clear()
    }

    @Test
    fun `2 the next build names it, once`() {
        val e = assertFailsWith<IllegalStateException> { VmHarness.build(store) }
        assertContains(e.message.orEmpty(), "VmHarnessLeakTest.1 a test clears its store by itself")
        VmHarness.awaitStartupLoaded(VmHarness.build(store))
    }
}
