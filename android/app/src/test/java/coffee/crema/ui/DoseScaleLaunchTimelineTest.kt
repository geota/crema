package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ble.ScaleSlot
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals

/**
 * The launch reconnect timeline with and without a remembered dose scale
 * (#665, the lead's "a second scale manager must not delay the cup scale's
 * or the DE1's connect"): every link's first step out of IDLE, on the main
 * looper's clock from the VM's construction. The DE1 and the cup scale start
 * at the same moment, in the same states, whether or not a dose scale is
 * remembered, and the dose link starts after both.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class DoseScaleLaunchTimelineTest {

    private val store = ViewModelStore()
    private val watch = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    @After
    fun tearDown() {
        watch.cancel()
        VmHarness.end(store)
    }

    private data class Step(val link: String, val state: String, val atMs: Long, val order: Int)

    private fun <T> field(vm: MainViewModel, type: Class<T>): List<T> =
        MainViewModel::class.java.declaredFields.filter { it.type == type }
            .map { f -> f.isAccessible = true; type.cast(f.get(vm)) }

    /** A launch with the DE1 and the cup scale remembered, and the dose scale if [dose]. */
    private fun launch(dose: Boolean): List<Step> {
        val doseJson = if (dose) ""","doseScaleAddress":"AA:BB:CC:DD:EE:03","doseScaleName":"BOOKOO_SC 3333"""" else ""
        File(VmHarness.app().filesDir, "prefs.json").writeText(
            """{"de1Address":"AA:BB:CC:DD:EE:01","scaleAddress":"AA:BB:CC:DD:EE:02","scaleName":"BOOKOO_SC 2222"$doseJson}""",
        )
        val t0 = SystemClock.uptimeMillis()
        val vm = VmHarness.build(store)
        val steps = mutableListOf<Step>()
        fun <S> track(link: String, flow: StateFlow<S>, idle: S) {
            watch.launch {
                var last: S = idle
                flow.collect { s ->
                    if (s != last && steps.none { it.link == link }) steps += Step(link, s.toString(), SystemClock.uptimeMillis() - t0, steps.size)
                    last = s
                }
            }
        }
        track("DE1", field(vm, De1BleManager::class.java).single().state, De1BleManager.State.IDLE)
        val scales = field(vm, ScaleBleManager::class.java)
        track("cup scale", scales.single { it.slot == ScaleSlot.CUP }.state, ScaleBleManager.State.IDLE)
        track("dose scale", scales.single { it.slot == ScaleSlot.DOSE }.state, ScaleBleManager.State.IDLE)
        VmHarness.idle()
        // The whole startup load, not just the prefs (#938): the prefs mark
        // themselves loaded before the cup seed (IO) and the connect sweep that
        // follows it. Waiting only for the prefs let the clock below run ahead
        // of a slow seed, to the next delayed task (500 ms on), and the links
        // then started there.
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.advance(2_000)
        VmHarness.end(store)
        return steps
    }

    @Test
    fun `a remembered dose scale delays neither the DE1 nor the cup scale`() {
        val without = launch(dose = false)
        val with = launch(dose = true)
        println("launch timeline, no dose scale: $without")
        println("launch timeline, dose scale remembered: $with")
        assertEquals(without.filter { it.link != "dose scale" }, with.filter { it.link != "dose scale" })
        val dose = with.single { it.link == "dose scale" }
        assert(with.filter { it.link != "dose scale" }.all { it.order < dose.order }) { "the dose link starts last: $with" }
    }
}
