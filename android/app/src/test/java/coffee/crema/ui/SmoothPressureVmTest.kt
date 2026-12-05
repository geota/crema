package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.ui.screens.smoothedPressure
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertSame

/**
 * "Smooth pressure curve" (X8, #630): a real, saved, shared setting on
 * Android, and the live chart draws the core's smoothed pressure.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SmoothPressureVmTest {
    private val store = ViewModelStore()

    @After fun tearDown() { store.clear(); VmHarness.idle() }

    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    @Test
    fun `the switch is saved, survives a relaunch and travels in the shared settings`() {
        val vm = build()
        assertNull(vm.ui.value.smoothPressure, "never set: read as on")
        assertNull(vm.ui.value.commonSettings().smoothPressure, "on is unset in the shared settings")
        vm.setSmoothPressure(false)
        VmHarness.idle()
        assertEquals(false, vm.ui.value.commonSettings().smoothPressure)
        store.clear()
        VmHarness.idle()
        val again = build()
        assertEquals(false, again.ui.value.smoothPressure)
    }

    private fun sample(ms: Long, p: Float) = TelemetrySample(
        elapsedMs = ms, pressure = p, flow = 0f, headTemp = 0f, mixTemp = 0f, weight = null, weightFlow = null,
        dispensedVolume = 0f, resistance = null, resistanceWeight = null, setHeadTemp = 0f, setGroupPressure = 0f, setGroupFlow = 0f,
    )

    @Test
    fun `the chart draws the core's trailing mean`() {
        val samples = listOf(1f, 2f, 3f, 4f, 5f, 6f, 12f).mapIndexed { i, p -> sample(i * 200L, p) }
        val drawn = smoothedPressure(samples).map { it.pressure }
        assertEquals(listOf(1f, 1.5f, 2f, 2.5f, 3f, 4f, 6f), drawn)
        // Everything but the pressure is as recorded.
        assertEquals(samples.map { it.elapsedMs }, smoothedPressure(samples).map { it.elapsedMs })
    }

    @Test
    fun `a failed core call draws the samples as recorded`() {
        val samples = listOf(sample(0, 1f), sample(200, 3f))
        assertSame(samples, smoothedPressure(samples) { error("no native library") })
    }
}
