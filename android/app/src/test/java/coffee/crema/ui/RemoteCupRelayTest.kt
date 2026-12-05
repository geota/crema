package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.CupField
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * A remote's edits to the hub's cup (#662, the #751 review's probes): it
 * relays only the value it changed, shows its edit before the hub's snapshot
 * comes back, and sends a ↺ as a clear of that value, never a value worked
 * out from its own view of the hub's cup.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RemoteCupRelayTest {
    private val store = ViewModelStore()
    private val fixture = RemoteFixture(store)

    @After fun tearDown() = VmHarness.end(store)

    private fun brewSends(n: Int): List<Pair<String, String>> {
        VmHarness.idleUntil("$n brew controls at the hub") {
            fixture.handled.count { it.first == "quickAdjustBrew" || it.first == "resetBrew" } >= n
        }
        return fixture.handled.filter { it.first == "quickAdjustBrew" || it.first == "resetBrew" }
    }

    /** Probe 1: "Start from this shot" sends the shot's own values, not the
     *  hub's cup from before the pick (it was 20 g / 40 g / 94 °C / 6 s). */
    @Test
    fun `start from this shot on a remote sends only the shot's values`() {
        coffee.crema.persist.SafeFile.openAllForTest()
        runBlocking {
            assertTrue(HistoryStore(VmHarness.app(), coreJson).save(listOf(StoredShot(id = "shot-dose", completedAtMs = 1_000L, durationMs = 30_000, doseG = 18.5f))))
        }
        val vm = fixture.start()
        fixture.push()
        vm.startFromShot("shot-dose")
        assertEquals(listOf("quickAdjustBrew" to "18.5,,,"), brewSends(1))
    }

    /** Probe 2: two quick dose taps both arrive, each with just the dose; the
     *  hub's yield is never sent, so a ratio there keeps following the dose. */
    @Test
    fun `two quick dose taps relay both, and only the dose`() {
        fixture.holdReplies = true
        val vm = fixture.start()
        fixture.push()
        assertEquals(20.0, vm.ui.value.effectiveBrew().dose, 0.001)
        // The hub hasn't answered the first tap when the second comes.
        vm.setCupValue(CupField.Dose, vm.ui.value.effectiveBrew().dose + 0.5)
        VmHarness.idle()
        vm.setCupValue(CupField.Dose, vm.ui.value.effectiveBrew().dose + 0.5)
        VmHarness.idle()
        assertEquals(21.0, vm.ui.value.effectiveBrew().dose, 0.001, "the edits show before the hub's snapshot")
        fixture.holdReplies = false
        assertEquals(listOf("quickAdjustBrew" to "20.5,,,", "quickAdjustBrew" to "21.0,,,"), brewSends(2))
    }

    /** Probe 3: the remote's ↺ on the yield sends a clear of it; the hub
     *  works out the yield at its own dose. */
    @Test
    fun `a remote's reset of the yield sends a clear`() {
        val vm = fixture.start()
        fixture.push()
        vm.setCupValue(CupField.Yield, null)
        assertEquals(listOf("resetBrew" to "yield"), brewSends(1))
    }

    /** #751's re-review: a refused edit's cup goes back to the hub's at
     *  once, not at the next snapshot, so the remote never shows a target the
     *  hub won't stop at. The same re-read runs on an ack and on a drop. */
    @Test
    fun `a refused dose edit puts the hub's cup back without a snapshot`() {
        fixture.refused += "quickAdjustBrew"
        fixture.holdReplies = true
        val vm = fixture.start()
        fixture.push()
        vm.setCupValue(CupField.Dose, 20.5)
        VmHarness.idleUntil("the edit shows over the hub's cup") {
            vm.ui.value.resolvedCup?.dose?.value?.let { kotlin.math.abs(it - 20.5) < 0.001 } == true
        }
        fixture.holdReplies = false
        assertEquals(listOf("quickAdjustBrew" to "20.5,,,"), brewSends(1))
        VmHarness.idleUntil("the hub's cup again") {
            vm.ui.value.resolvedCup?.dose?.value?.let { kotlin.math.abs(it - 20.0) < 0.001 } == true
        }
    }

    /** #806 review: an accepted edit stays shown until the snapshot that
     *  carries it; the ack alone doesn't bring the hub's old value back (so
     *  the next tap builds on it). */
    @Test
    fun `an acked edit stays shown until the hub's snapshot`() {
        val vm = fixture.start()
        fixture.push()
        vm.setCupValue(CupField.Dose, 20.5)
        assertEquals(listOf("quickAdjustBrew" to "20.5,,,"), brewSends(1))
        VmHarness.idleUntil("the edit settled") { VmHarness.ownState(vm).mirror?.pending.isNullOrEmpty() }
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(20.5, vm.ui.value.effectiveBrew().dose, 0.001, "not the hub's old 20 g")
        vm.setCupValue(CupField.Dose, vm.ui.value.effectiveBrew().dose + 0.5)
        assertEquals(listOf("quickAdjustBrew" to "20.5,,,", "quickAdjustBrew" to "21.0,,,"), brewSends(2))
    }
}

