package coffee.crema.ble

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * The link scheduler: one attempt on the radio at a time, in role order, only
 * after a sighting (or the user's short direct Retry), with the scan paused
 * while one runs.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class LinkSchedulerTest {

    private class Handle(override val address: String) : BleTransport.DeviceHandle {
        override val name: String? = null
    }

    private val de1 = Handle("DE:01")
    private val cup = Handle("CU:01")
    private val dose = Handle("DO:01")
    private val grinder = Handle("GR:01")

    private class Rig(val scheduler: LinkScheduler<String>, val scanRunning: MutableStateFlow<Boolean>) {
        var keepers = 0
    }

    private fun TestScope.rig(): Rig {
        val running = MutableStateFlow(true)
        lateinit var r: Rig
        val known = setOf(de1, cup, dose, grinder).map { it.address }
        val s = LinkScheduler<String>(
            scope = backgroundScope,
            nowMs = { currentTime },
            isKnown = { it in known },
            keepScanning = {
                r.keepers++
                try {
                    awaitCancellation()
                } finally {
                    r.keepers--
                }
            },
            scanRunning = running,
        )
        r = Rig(s, running)
        return r
    }

    private fun sighted(role: LinkRole, device: BleTransport.DeviceHandle, urgent: Boolean = false) =
        LinkRequest(role, device, Admission.Sighted(LinkScheduler.SIGHTING_WAIT_MS), urgent)

    @Test
    fun `an attempt waits for a sighting, then runs with the scan paused after a settle`() = runTest {
        val r = rig()
        var startedAt = -1L
        var pausedDuring = false
        val attempt = async {
            r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) {
                startedAt = currentTime
                pausedDuring = r.scheduler.scanPaused.value
                "linked"
            }
        }
        advanceTimeBy(3_000)
        assertEquals(-1L, startedAt, "no connect to a scale that hasn't advertised")
        assertEquals(1, r.keepers, "the scan runs while it waits")
        r.scheduler.sighted(cup.address)
        runCurrent()
        assertTrue(r.scheduler.scanPaused.value, "the scan stops for the connect")
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        assertEquals("linked", attempt.await())
        assertEquals(3_000L + LinkScheduler.PAUSE_MS, startedAt, "connects ${LinkScheduler.PAUSE_MS}ms after the scan stopped")
        assertTrue(pausedDuring)
        assertFalse(r.scheduler.scanPaused.value, "the scan runs again after")
        assertEquals(0, r.keepers)
    }

    @Test
    fun `an absent device fails the attempt without ever taking the radio`() = runTest {
        val r = rig()
        var ran = false
        val attempt = async {
            runCatching { r.scheduler.admit(sighted(LinkRole.DOSE_SCALE, dose)) { ran = true } }
        }
        advanceTimeBy(LinkScheduler.SIGHTING_WAIT_MS + 1)
        assertTrue(attempt.await().exceptionOrNull() is DeviceNotSeenException)
        assertFalse(ran)
        assertFalse(r.scheduler.scanPaused.value)
    }

    @Test
    fun `the sighting wait starts when a scan is up`() = runTest {
        val r = rig()
        r.scanRunning.value = false
        val attempt = async { runCatching { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { "linked" } } }
        // The scan start waits for Android's budget for 20 s; the sighting
        // wait hasn't started yet.
        advanceTimeBy(20_000)
        r.scanRunning.value = true
        advanceTimeBy(LinkScheduler.SIGHTING_WAIT_MS - 1_000)
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        assertEquals("linked", attempt.await().getOrNull())
    }

    @Test
    fun `devices seen at once connect one at a time in role order, back to back`() = runTest {
        val r = rig()
        val order = mutableListOf<String>()
        val gates = List(4) { CompletableDeferred<Unit>() }
        fun go(role: LinkRole, device: BleTransport.DeviceHandle, i: Int) = async {
            r.scheduler.admit(sighted(role, device)) {
                order += role.name
                gates[i].await()
            }
        }
        // Registered lowest first, so the order is the scheduler's.
        val attempts = listOf(go(LinkRole.GRINDER, grinder, 0), go(LinkRole.DOSE_SCALE, dose, 1), go(LinkRole.CUP_SCALE, cup, 2), go(LinkRole.DE1, de1, 3))
        runCurrent()
        for (d in listOf(grinder, dose, cup, de1)) r.scheduler.sighted(d.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        assertEquals(listOf("DE1"), order, "only the DE1 holds the radio")
        // The DE1 takes 3 s: past the 2 s freshness, but the others were seen
        // when the scan stopped, so they follow without a new scan.
        advanceTimeBy(3_000)
        gates[3].complete(Unit)
        runCurrent()
        assertEquals(listOf("DE1", "CUP_SCALE"), order)
        assertTrue(r.scheduler.scanPaused.value, "no scan between back-to-back connects")
        gates[2].complete(Unit)
        runCurrent()
        gates[1].complete(Unit)
        runCurrent()
        gates[0].complete(Unit)
        attempts.forEach { it.await() }
        assertEquals(listOf("DE1", "CUP_SCALE", "DOSE_SCALE", "GRINDER"), order)
        assertFalse(r.scheduler.scanPaused.value)
    }

    @Test
    fun `a device not seen before the pause waits for the scan to run again`() = runTest {
        val r = rig()
        val de1Done = CompletableDeferred<Unit>()
        val first = async { r.scheduler.admit(sighted(LinkRole.DE1, de1)) { de1Done.await() } }
        runCurrent()
        r.scheduler.sighted(de1.address)
        runCurrent()
        var cupRan = false
        val second = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { cupRan = true } }
        advanceTimeBy(1_000)
        de1Done.complete(Unit)
        first.await()
        runCurrent()
        assertFalse(r.scheduler.scanPaused.value, "nobody seen can go: the scan resumes")
        assertFalse(cupRan)
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        second.await()
        assertTrue(cupRan)
    }

    @Test
    fun `the user's Retry connects without a sighting, capped at 4 s`() = runTest {
        val r = rig()
        val retry = async {
            runCatching {
                r.scheduler.admit(LinkRequest(LinkRole.DOSE_SCALE, dose, Admission.Direct(LinkScheduler.USER_RETRY_MS), urgent = true)) {
                    awaitCancellation()
                }
            }
        }
        runCurrent()
        assertEquals(0, r.keepers, "a direct attempt needs no scan")
        advanceTimeBy(LinkScheduler.PAUSE_MS + LinkScheduler.USER_RETRY_MS + 1)
        val failure = retry.await().exceptionOrNull()
        assertTrue(failure is BleLinkException && failure !is DeviceNotSeenException, "abandoned after 4 s: $failure")
        assertFalse(r.scheduler.scanPaused.value, "the radio is free again")
    }

    @Test
    fun `an attempt that overruns gives the radio to the next`() = runTest {
        val r = rig()
        val hung = async { runCatching { r.scheduler.admit(sighted(LinkRole.DE1, de1)) { awaitCancellation() } } }
        var cupAt = -1L
        val next = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { cupAt = currentTime } }
        runCurrent()
        r.scheduler.sighted(de1.address)
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + LinkScheduler.ATTEMPT_MS + 1)
        assertTrue(hung.await().exceptionOrNull() is BleLinkException)
        next.await()
        assertEquals(LinkScheduler.PAUSE_MS + LinkScheduler.ATTEMPT_MS, cupAt)
    }

    @Test
    fun `a kicked attempt goes first`() = runTest {
        val r = rig()
        val holder = CompletableDeferred<Unit>()
        val order = mutableListOf<String>()
        val first = async { r.scheduler.admit(sighted(LinkRole.DE1, de1)) { holder.await() } }
        runCurrent()
        r.scheduler.sighted(de1.address)
        runCurrent()
        val cupAttempt = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { order += "cup" } }
        val doseAttempt = async { r.scheduler.admit(sighted(LinkRole.DOSE_SCALE, dose, urgent = true)) { order += "dose" } }
        runCurrent()
        // Both were seen before the scan stopped for the DE1.
        r.scheduler.sighted(cup.address)
        r.scheduler.sighted(dose.address)
        runCurrent()
        holder.complete(Unit)
        first.await()
        cupAttempt.await()
        doseAttempt.await()
        assertEquals(listOf("dose", "cup"), order)
    }

    @Test
    fun `a shot holds the dose scale and grinder back, not the cup scale`() = runTest {
        val r = rig()
        r.scheduler.setShotActive(true)
        val ran = mutableListOf<String>()
        val doseAttempt = async { r.scheduler.admit(sighted(LinkRole.DOSE_SCALE, dose)) { ran += "dose" } }
        val cupAttempt = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { ran += "cup" } }
        runCurrent()
        r.scheduler.sighted(dose.address)
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        cupAttempt.await()
        assertEquals(listOf("cup"), ran)
        // Still advertising while the shot runs.
        repeat(5) {
            advanceTimeBy(1_000)
            r.scheduler.sighted(dose.address)
        }
        runCurrent()
        assertEquals(listOf("cup"), ran, "the dose scale waits out the shot")
        r.scheduler.setShotActive(false)
        r.scheduler.sighted(dose.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        doseAttempt.await()
        assertEquals(listOf("cup", "dose"), ran)
    }

    @Test
    fun `a cancelled waiter or holder frees the radio`() = runTest {
        val r = rig()
        val holder = async { r.scheduler.admit(sighted(LinkRole.DE1, de1)) { awaitCancellation() } }
        runCurrent()
        r.scheduler.sighted(de1.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        assertTrue(r.scheduler.scanPaused.value)
        holder.cancel()
        runCurrent()
        assertFalse(r.scheduler.scanPaused.value)
        var ran = false
        val next = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { ran = true } }
        runCurrent()
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        next.await()
        assertTrue(ran)
    }

    @Test
    fun `the scan runs fast in front or for an urgent attempt, balanced behind`() = runTest {
        val r = rig()
        assertTrue(r.scheduler.lowLatency.value)
        r.scheduler.setForeground(false)
        assertFalse(r.scheduler.lowLatency.value)
        val kicked = async { runCatching { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup, urgent = true)) {} } }
        runCurrent()
        assertTrue(r.scheduler.lowLatency.value, "a kick turns the scan up")
        kicked.cancel()
        runCurrent()
        assertFalse(r.scheduler.lowLatency.value)
    }

    @Test
    fun `sightings are kept only for this app's devices, and only while fresh`() = runTest {
        val r = rig()
        // A busy café: every phone nearby advertises, with rotating random
        // addresses. None of them is recorded.
        repeat(10_000) { i ->
            r.scheduler.sighted("%02X:%02X:%02X:00:00:00".format(i shr 16 and 0xff, i shr 8 and 0xff, i and 0xff), "phone")
        }
        assertEquals(0, r.scheduler.sightingCount())
        // The app's own devices are, with what they advertised as.
        r.scheduler.sighted(cup.address, "cup peripheral")
        assertEquals("cup peripheral", r.scheduler.lastSighting(cup.address))
        assertEquals(1, r.scheduler.sightingCount())
        // An address an attempt waits for is recorded, known or not.
        val stranger = Handle("AB:CD:EF:00:00:01")
        val waiting = async { runCatching { r.scheduler.admit(sighted(LinkRole.DOSE_SCALE, stranger)) { "linked" } } }
        runCurrent()
        r.scheduler.sighted(stranger.address, "stranger")
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        assertEquals("linked", waiting.await().getOrNull())
        // Past the freshness window, the next sighting evicts the stale ones.
        advanceTimeBy(LinkScheduler.FRESH_MS + 1)
        r.scheduler.sighted(de1.address, "de1 peripheral")
        assertEquals(1, r.scheduler.sightingCount(), "only the DE1's fresh sighting is left")
        assertEquals(null, r.scheduler.lastSighting(cup.address))
    }
}
