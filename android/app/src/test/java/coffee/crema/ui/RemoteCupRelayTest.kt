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
import kotlin.test.assertNotNull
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

    @After fun tearDown() {
        VmHarness.end(store)
        fixture.kill()
    }

    private fun brewSends(n: Int): List<Pair<String, String>> {
        VmHarness.idleUntil("$n brew controls at the hub") {
            fixture.handled.count { it.first == "adjustCup" || it.first == "resetCup" } >= n
        }
        return fixture.handled.filter { it.first == "adjustCup" || it.first == "resetCup" }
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
        assertEquals(listOf("adjustCup" to """{"dose":18.5}"""), brewSends(1))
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
        assertEquals(listOf("adjustCup" to """{"dose":20.5}""", "adjustCup" to """{"dose":21.0}"""), brewSends(2))
    }

    /** A read of the cup begun before a tap and done after it (the lane's, as a
     *  snapshot lands) doesn't put the dose from before the tap back. */
    @Test
    fun `a slow read of the cup never undoes a later tap`() {
        fixture.holdReplies = true
        val vm = fixture.start()
        fixture.push()
        VmHarness.settleCup(vm)
        vm.setCupValue(CupField.Dose, 20.5)
        val session = VmHarness.session(vm)
        val reading = java.util.concurrent.CountDownLatch(1)
        val tapped = java.util.concurrent.CountDownLatch(1)
        val main = Thread.currentThread()
        session.beforeCupShows = {
            if (Thread.currentThread() !== main) {
                reading.countDown()
                tapped.await(20, java.util.concurrent.TimeUnit.SECONDS)
            }
        }
        try {
            session.refreshCup()
            VmHarness.idleUntil("the lane's read") { reading.count == 0L }
            vm.setCupValue(CupField.Dose, 21.0)
        } finally {
            tapped.countDown()
        }
        VmHarness.settleCup(vm)
        assertEquals(21.0, vm.ui.value.effectiveBrew().dose, 0.001)
        fixture.holdReplies = false
    }

    /** Probe 3: the remote's ↺ on the yield sends a clear of it; the hub
     *  works out the yield at its own dose. */
    @Test
    fun `a remote's reset of the yield sends a clear`() {
        val vm = fixture.start()
        fixture.push()
        vm.setCupValue(CupField.Yield, null)
        assertEquals(listOf("resetCup" to "yield"), brewSends(1))
    }

    /** #751's re-review: a refused edit's cup goes back to the hub's at
     *  once, not at the next snapshot, so the remote never shows a target the
     *  hub won't stop at. The same re-read runs on an ack and on a drop. */
    @Test
    fun `a refused dose edit puts the hub's cup back without a snapshot`() {
        fixture.refused += "adjustCup"
        fixture.holdReplies = true
        val vm = fixture.start()
        fixture.push()
        vm.setCupValue(CupField.Dose, 20.5)
        VmHarness.idleUntil("the edit shows over the hub's cup") {
            vm.ui.value.resolvedCup?.dose?.value?.let { kotlin.math.abs(it - 20.5) < 0.001 } == true
        }
        fixture.holdReplies = false
        assertEquals(listOf("adjustCup" to """{"dose":20.5}"""), brewSends(1))
        VmHarness.idleUntil("the hub's cup again") {
            vm.ui.value.resolvedCup?.dose?.value?.let { kotlin.math.abs(it - 20.0) < 0.001 } == true
        }
    }

    /** #663: a remote's ratio relays as the ratio itself, and the remote then
     *  shows the hub's resolved cup with its sources, from the snapshot. */
    @Test
    fun `remote_adjust_cup_sets_hub_cup_with_sources`() {
        val vm = fixture.start()
        fixture.current = RemoteFixture.S
        fixture.push()
        fixture.echoEdits = true
        vm.setCupValue(CupField.Ratio, 2.5)
        assertEquals(listOf("adjustCup" to """{"ratio":2.5}"""), brewSends(1))
        VmHarness.idleUntil("the edit settled") { VmHarness.ownState(vm).mirror?.pending.isNullOrEmpty() }
        // A real hub's next snapshot comes after the reply (its lane's
        // CupChanged): the remote then shows the hub's resolved cup.
        fixture.push(fixture.current)
        VmHarness.idleUntil("the hub's resolved cup") {
            vm.ui.value.resolvedCup == fixture.current.cup?.resolved && VmHarness.ownState(vm).mirror?.pending.isNullOrEmpty()
        }
        val cup = vm.ui.value.resolvedCup!!
        assertEquals(coffee.crema.core.YieldTarget.Ratio(2.5f), cup.yieldTarget)
        assertEquals(coffee.crema.core.Level.Cup, cup.yieldG.from)
        assertEquals(50f, cup.yieldG.value, "1:2.5 at the hub's 20 g")
    }

    /** #663: Reset on a remote sends `resetCup` and the hub's cup comes back
     *  with no changes. */
    @Test
    fun `remote_reset_cup_ends_changes`() {
        val vm = fixture.start()
        fixture.current = RemoteFixture.S
        fixture.push()
        fixture.echoEdits = true
        vm.resetCup()
        assertEquals(listOf("resetCup" to ""), brewSends(1))
        VmHarness.idleUntil("the hub's cup with no changes") {
            VmHarness.ownState(vm).mirror?.snapshot?.cup?.changes == coffee.crema.core.CupChanges() &&
                VmHarness.ownState(vm).mirror?.pending.isNullOrEmpty()
        }
        assertEquals(null, vm.ui.value.brewParams, "no changes left")
    }

    /** #663: machine settings stay the hub's; a remote never relays them. */
    @Test
    fun `remote_set_qc_still_refused`() {
        val vm = fixture.start()
        fixture.push()
        vm.setQcSteamTime(RemoteFixture.S.qcSteamTimeS + 5f)
        VmHarness.idle()
        assertTrue(fixture.handled.none { it.first.startsWith("setQc") && it.first != "setQcGrind" }, "${fixture.handled}")
        assertEquals(RemoteFixture.S.qcSteamTimeS, vm.ui.value.qcSteamTimeS)
    }

    /** #806 review: an accepted edit stays shown until the snapshot that
     *  carries it; the ack alone doesn't bring the hub's old value back (so
     *  the next tap builds on it). */
    @Test
    fun `an acked edit stays shown until the hub's snapshot`() {
        val vm = fixture.start()
        fixture.push()
        vm.setCupValue(CupField.Dose, 20.5)
        assertEquals(listOf("adjustCup" to """{"dose":20.5}"""), brewSends(1))
        VmHarness.idleUntil("the edit settled") { VmHarness.ownState(vm).mirror?.pending.isNullOrEmpty() }
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(20.5, vm.ui.value.effectiveBrew().dose, 0.001, "not the hub's old 20 g")
        vm.setCupValue(CupField.Dose, vm.ui.value.effectiveBrew().dose + 0.5)
        assertEquals(listOf("adjustCup" to """{"dose":20.5}""", "adjustCup" to """{"dose":21.0}"""), brewSends(2))
    }

    /** #915: a hub's snapshot ahead of the reply still has the old cup (a
     *  time to ready push, or an earlier read). The accepted edit stays shown
     *  through a re-read of the lane until the snapshot that carries it. */
    @Test
    fun `an old cup pushed before the reply doesn't bring the hub's old dose back`() {
        val vm = fixture.start()
        fixture.current = RemoteFixture.S
        fixture.push()
        fixture.echoEdits = true
        fixture.staleBeforeReply = true
        vm.setCupValue(CupField.Dose, 20.5)
        assertEquals(listOf("adjustCup" to """{"dose":20.5}"""), brewSends(1))
        VmHarness.idleUntil("the edit settled") { VmHarness.ownState(vm).mirror?.pending.isNullOrEmpty() }
        assertTrue(VmHarness.ownState(vm).mirror?.cupHeld == true, "the old cup's snapshot didn't count")
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(20.5, vm.ui.value.effectiveBrew().dose, 0.001, "not the hub's old 20 g")
        fixture.pushApplied()
        VmHarness.idleUntil("the hub's cup with the edit") {
            VmHarness.ownState(vm).mirror?.cupHeld == false && vm.ui.value.resolvedCup == fixture.current.cup?.resolved
        }
        assertEquals(20.5, vm.ui.value.effectiveBrew().dose, 0.001)
    }

    /** #816 review: the `g | 1:x` toggle works on a remote, relaying the
     *  switched yield; a ratio's ↺ has an Undo that relays the ratio. */
    @Test
    fun `a remote's toggle and ratio reset Undo relay the ratio`() {
        val vm = fixture.start()
        fixture.current = RemoteFixture.S
        fixture.push()
        fixture.echoEdits = true
        // The hub's 20 g / 40 g in grams: to 1:x relays 1:2.
        vm.setCupYieldMode(coffee.crema.core.YieldMode.Ratio)
        assertEquals(listOf("adjustCup" to """{"ratio":2.0}"""), brewSends(1))
        VmHarness.idleUntil("settled") { VmHarness.ownState(vm).mirror?.pending.isNullOrEmpty() }
        fixture.push(fixture.current)
        VmHarness.idleUntil("the hub's ratio") { vm.ui.value.resolvedCup?.yieldTarget is coffee.crema.core.YieldTarget.Ratio }
        val item = assertNotNull(vm.cupView()).items.first { it.field == CupField.Ratio }
        vm.resetCupItem(item)
        // `vm.ui` is the effective projection, collected on the VM's scope: it
        // shows the Undo once that collection runs, not inside the call.
        VmHarness.idleUntil("a ratio's reset has an Undo") { vm.ui.value.cupResetUndo != null }
        val notice = assertNotNull(vm.ui.value.cupResetUndo, "a ratio's reset has an Undo")
        VmHarness.idleUntil("the reset sent") { brewSends(2).size == 2 }
        VmHarness.idleUntil("settled") { VmHarness.ownState(vm).mirror?.pending.isNullOrEmpty() }
        fixture.push(fixture.current)
        VmHarness.idle()
        vm.undoCupReset(notice.seq)
        assertEquals("adjustCup" to """{"ratio":2.0}""", brewSends(3).last())
    }
}

