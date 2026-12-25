package coffee.crema.ble

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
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
    private val thermometer = Handle("TH:01")
    private val otherDose = Handle("DO:02")

    private class Rig(
        val scheduler: LinkScheduler<String>,
        val scanRunning: MutableStateFlow<Boolean>,
        val known: MutableSet<String>,
    ) {
        var keepers = 0
    }

    private fun TestScope.rig(): Rig {
        val running = MutableStateFlow(true)
        lateinit var r: Rig
        val known = setOf(de1, cup, dose, grinder, otherDose).map { it.address }.toMutableSet()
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
        r = Rig(s, running, known)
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
        val gates = List(5) { CompletableDeferred<Unit>() }
        fun go(role: LinkRole, device: BleTransport.DeviceHandle, i: Int) = async {
            r.scheduler.admit(sighted(role, device)) {
                order += role.name
                gates[i].await()
            }
        }
        // Registered lowest first, so the order is the scheduler's.
        val attempts = listOf(
            go(LinkRole.THERMOMETER, thermometer, 4), go(LinkRole.GRINDER, grinder, 0),
            go(LinkRole.DOSE_SCALE, dose, 1), go(LinkRole.CUP_SCALE, cup, 2), go(LinkRole.DE1, de1, 3),
        )
        runCurrent()
        for (d in listOf(thermometer, grinder, dose, cup, de1)) r.scheduler.sighted(d.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        assertEquals(listOf("DE1"), order, "only the DE1 holds the radio")
        // The DE1 takes 1 s: the others' sightings are still fresh at their
        // grants, so they follow without a new scan.
        advanceTimeBy(1_000)
        gates[3].complete(Unit)
        runCurrent()
        assertEquals(listOf("DE1", "CUP_SCALE"), order)
        assertTrue(r.scheduler.scanPaused.value, "no scan between back-to-back connects")
        gates[2].complete(Unit)
        runCurrent()
        gates[1].complete(Unit)
        runCurrent()
        gates[0].complete(Unit)
        runCurrent()
        gates[4].complete(Unit)
        attempts.forEach { it.await() }
        assertEquals(listOf("DE1", "CUP_SCALE", "DOSE_SCALE", "GRINDER", "THERMOMETER"), order)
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
        // The cup scale's sighting aged while the DE1 held the radio, and the
        // 20 s paused didn't count against its own wait: the scan runs again.
        assertFalse(r.scheduler.scanPaused.value)
        assertEquals(-1L, cupAt)
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        next.await()
        assertEquals(LinkScheduler.PAUSE_MS * 2 + LinkScheduler.ATTEMPT_MS + 1, cupAt)
    }

    @Test
    fun `the DE1 goes first among those who can go, a kick first within a role`() = runTest {
        val r = rig()
        val holder = CompletableDeferred<Unit>()
        val order = mutableListOf<String>()
        val first = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { holder.await() } }
        runCurrent()
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        fun go(role: LinkRole, device: BleTransport.DeviceHandle, urgent: Boolean, tag: String) =
            async { r.scheduler.admit(sighted(role, device, urgent)) { order += tag } }
        // Codex #1062: a kicked grinder used to win the slot over a ready DE1.
        val attempts = listOf(
            go(LinkRole.GRINDER, grinder, urgent = true, "grinder"),
            go(LinkRole.DOSE_SCALE, dose, urgent = false, "dose"),
            go(LinkRole.DOSE_SCALE, otherDose, urgent = true, "kicked dose"),
            go(LinkRole.DE1, de1, urgent = false, "de1"),
        )
        runCurrent()
        for (d in listOf(grinder, dose, otherDose, de1)) r.scheduler.sighted(d.address)
        holder.complete(Unit)
        first.await()
        attempts.forEach { it.await() }
        assertEquals(listOf("de1", "kicked dose", "dose", "grinder"), order)
    }

    @Test
    fun `an unseen DE1 doesn't hold up a device that was seen`() = runTest {
        val r = rig()
        var cupRan = false
        val de1Attempt = async { runCatching { r.scheduler.admit(sighted(LinkRole.DE1, de1)) {} } }
        val cupAttempt = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { cupRan = true } }
        runCurrent()
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        cupAttempt.await()
        assertTrue(cupRan)
        de1Attempt.cancel()
    }

    @Test
    fun `a sighting from before a long hold doesn't get the radio`() = runTest {
        val r = rig()
        // Codex #1062: the DE1 got the slot at 19.3 s on a sighting from 0 s.
        val holder = async { runCatching { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { awaitCancellation() } } }
        var de1At = -1L
        val de1Attempt = async { r.scheduler.admit(sighted(LinkRole.DE1, de1)) { de1At = currentTime } }
        runCurrent()
        r.scheduler.sighted(cup.address)
        runCurrent()
        advanceTimeBy(1)
        r.scheduler.sighted(de1.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + LinkScheduler.ATTEMPT_MS)
        assertTrue(holder.await().exceptionOrNull() is BleLinkException)
        runCurrent()
        assertEquals(-1L, de1At, "a DE1 last heard 20 s ago may have gone back to sleep")
        assertFalse(r.scheduler.scanPaused.value, "the scan runs again to hear it")
        r.scheduler.sighted(de1.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        de1Attempt.await()
        assertTrue(de1At > LinkScheduler.ATTEMPT_MS)
    }

    @Test
    fun `the packet that made a device known counts as its sighting`() = runTest {
        val r = rig()
        val fresh = Handle("FE:ED:00:00:00:01")
        // The raw scan hook hears it before the transport has a handle for it.
        r.scheduler.sighted(fresh.address, "first packet")
        assertEquals(null, r.scheduler.lastSighting(fresh.address))
        // The transport makes the handle, then offers the same packet again
        // (NordicBleTransport.scan): the attempt that follows needs no second
        // advertisement.
        r.known += fresh.address
        r.scheduler.sighted(fresh.address, "first packet")
        var ran = false
        val attempt = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, fresh)) { ran = true } }
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        attempt.await()
        assertTrue(ran)
    }

    @Test
    fun `a sighting wakes a waiter whose scan never reported running`() = runTest {
        val r = rig()
        r.scanRunning.value = false
        // Codex #1062: the scan's brief "running" was conflated away and the
        // best waiter sat on the scan start, blocking everyone behind it.
        val order = mutableListOf<String>()
        val de1Attempt = async { r.scheduler.admit(sighted(LinkRole.DE1, de1)) { order += "de1" } }
        val cupAttempt = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { order += "cup" } }
        runCurrent()
        advanceTimeBy(1_000)
        r.scheduler.sighted(de1.address)
        r.scheduler.sighted(cup.address)
        runCurrent()
        de1Attempt.await()
        cupAttempt.await()
        assertEquals(listOf("de1", "cup"), order)
        assertTrue(currentTime < 2_000, "no stall: ${currentTime}ms")
        assertFalse(r.scheduler.scanPaused.value)
    }

    @Test
    fun `a waiter that can't go never keeps the scan paused`() = runTest {
        val r = rig()
        val holder = CompletableDeferred<Unit>()
        val first = async { r.scheduler.admit(sighted(LinkRole.DE1, de1)) { holder.await() } }
        runCurrent()
        r.scheduler.sighted(de1.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        // Unseen while the scan was paused.
        val cupAttempt = async { runCatching { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) {} } }
        runCurrent()
        r.scanRunning.value = false
        holder.complete(Unit)
        first.await()
        runCurrent()
        assertFalse(r.scheduler.scanPaused.value, "the scan resumes for the cup scale")
        assertEquals(1, r.keepers)
        // Its wait started over when the scan was let run: no failure yet.
        advanceTimeBy(LinkScheduler.SIGHTING_WAIT_MS / 2)
        assertTrue(cupAttempt.isActive)
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        assertTrue(cupAttempt.await().isSuccess)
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
    fun `a held attempt goes when the shot hold runs out, even if the shot's end never comes`() = runTest {
        val r = rig()
        r.scheduler.setShotActive(true)
        var ranAt = -1L
        val retry = async {
            r.scheduler.admit(LinkRequest(LinkRole.DOSE_SCALE, dose, Admission.Direct(LinkScheduler.USER_RETRY_MS), urgent = true)) {
                ranAt = currentTime
            }
        }
        assertEquals(180_000L, LinkScheduler.SHOT_HOLD_MAX_MS)
        advanceTimeBy(LinkScheduler.SHOT_HOLD_MAX_MS - 1)
        assertEquals(-1L, ranAt, "held while the shot runs")
        advanceTimeBy(LinkScheduler.PAUSE_MS + 2)
        retry.await()
        assertTrue(ranAt in LinkScheduler.SHOT_HOLD_MAX_MS..LinkScheduler.SHOT_HOLD_MAX_MS + LinkScheduler.PAUSE_MS, "ran at $ranAt")
    }

    /** #884: a grinder that switches itself off after grinding kept a full-speed scan on through the shot. */
    @Test
    fun `a device a shot holds back asks for no scan until the hold ends`() = runTest {
        val accessories = listOf(LinkRole.DOSE_SCALE to dose, LinkRole.GRINDER to grinder, LinkRole.THERMOMETER to thermometer)
        for ((role, device) in accessories) {
            val r = rig()
            var ran = false
            val attempt = async { runCatching { r.scheduler.admit(sighted(role, device)) { ran = true } } }
            runCurrent()
            assertEquals(1, r.keepers, "$role scans before the shot")
            advanceTimeBy(5_000)
            r.scheduler.setShotActive(true)
            runCurrent()
            assertEquals(0, r.keepers, "$role: no scan once the shot starts")
            // Longer than its sighting wait, whatever the scan does for others.
            advanceTimeBy(20_000)
            r.scanRunning.value = false
            advanceTimeBy(40_000)
            r.scanRunning.value = true
            r.scheduler.sighted(device.address)
            runCurrent()
            assertEquals(0, r.keepers, "$role: nor during it")
            assertTrue(attempt.isActive, "$role: the shot doesn't use up its sighting time")
            advanceTimeBy(3_000)
            r.scheduler.setShotActive(false)
            runCurrent()
            assertEquals(1, r.keepers, "$role scans again after it")
            // 5 s of its 12 s were used before the shot.
            advanceTimeBy(6_900)
            assertTrue(attempt.isActive, "$role: the rest of its sighting time is left")
            r.scheduler.sighted(device.address)
            advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
            attempt.await()
            assertTrue(ran, "$role connects after the shot")
            assertEquals(0, r.keepers)
        }
    }

    @Test
    fun `a device held back asks for the scan again when the hold runs out`() = runTest {
        val r = rig()
        r.scheduler.setShotActive(true)
        val attempt = async { runCatching { r.scheduler.admit(sighted(LinkRole.GRINDER, grinder)) { } } }
        advanceTimeBy(3 * 60_000L - 1)
        assertEquals(0, r.keepers)
        advanceTimeBy(2)
        assertEquals(1, r.keepers)
        advanceTimeBy(LinkScheduler.SIGHTING_WAIT_MS)
        assertTrue(attempt.await().exceptionOrNull() is DeviceNotSeenException, "its whole sighting time starts then")
    }

    private fun reconnectsMidShot(role: LinkRole, device: BleTransport.DeviceHandle) = runTest {
        val r = rig()
        r.scheduler.setShotActive(true)
        // Beside a grinder the same shot holds back.
        val held = async { runCatching { r.scheduler.admit(sighted(LinkRole.GRINDER, grinder)) { } } }
        val since = currentTime
        var ranAt = -1L
        val attempt = async { r.scheduler.admit(sighted(role, device)) { ranAt = currentTime } }
        runCurrent()
        assertEquals(1, r.keepers, "it scans, and only for itself")
        assertFalse(r.scheduler.scanPaused.value)
        assertTrue(r.scheduler.lowLatency.value, "at full speed in front")
        advanceTimeBy(8_000)
        r.scheduler.sighted(device.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        attempt.await()
        assertEquals(8_000 + LinkScheduler.PAUSE_MS, ranAt - since, "it connects as soon as it is seen")
        // One that never shows up still gives up after its own 12 s.
        advanceTimeBy(LinkScheduler.FRESH_MS + 1)
        val missing = async { runCatching { r.scheduler.admit(sighted(role, device)) { } } }
        advanceTimeBy(12_001)
        assertTrue(missing.await().exceptionOrNull() is DeviceNotSeenException)
        held.cancel()
    }

    @Test
    fun `the cup scale still scans and reconnects during a shot`() = reconnectsMidShot(LinkRole.CUP_SCALE, cup)

    @Test
    fun `the DE1 still scans and reconnects during a shot`() = reconnectsMidShot(LinkRole.DE1, de1)

    @Test
    fun `a background connect for the dose scale or grinder waits out a shot`() = runTest {
        val r = rig()
        val pending = LinkRequest(LinkRole.DOSE_SCALE, dose, Admission.Pending)
        val starts = mutableListOf<Long>()
        var released = 0
        val linked = CompletableDeferred<Unit>()
        // Armed before the shot: withdrawn when it starts, its link closed.
        val attempt = async {
            r.scheduler.admit(pending, release = { released++ }) {
                starts += currentTime
                linked.await()
                "linked"
            }
        }
        runCurrent()
        assertEquals(listOf(0L), starts)
        advanceTimeBy(1_000)
        r.scheduler.setShotActive(true)
        runCurrent()
        assertEquals(1, released, "withdrawn when the shot starts")
        advanceTimeBy(30_000)
        assertEquals(1, starts.size, "nothing connects, discovers or subscribes during the shot")
        r.scheduler.setShotActive(false)
        runCurrent()
        assertEquals(listOf(0L, 31_000L), starts, "armed again after it")
        linked.complete(Unit)
        assertEquals("linked", attempt.await())
        // The cup scale's background connect isn't held.
        r.scheduler.setShotActive(true)
        var cupRan = false
        r.scheduler.admit(LinkRequest(LinkRole.CUP_SCALE, cup, Admission.Pending)) { cupRan = true }
        assertTrue(cupRan)
    }

    @Test
    fun `a failed attempt closes its link before the next one starts`() = runTest {
        val r = rig()
        val events = mutableListOf<String>()
        val hung = async {
            runCatching {
                r.scheduler.admit(
                    sighted(LinkRole.CUP_SCALE, cup),
                    release = {
                        events += "close start"
                        kotlinx.coroutines.delay(1_000)
                        events += "close done"
                    },
                ) { awaitCancellation() }
            }
        }
        runCurrent()
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        val next = async { r.scheduler.admit(LinkRequest(LinkRole.DOSE_SCALE, dose, Admission.Direct(LinkScheduler.USER_RETRY_MS))) { events += "dose" } }
        advanceTimeBy(LinkScheduler.ATTEMPT_MS)
        assertEquals(listOf("close start"), events, "the slot is still held while the link closes")
        advanceTimeBy(1_000 + LinkScheduler.PAUSE_MS + 1)
        assertTrue(hung.await().exceptionOrNull() is BleLinkException)
        next.await()
        assertEquals(listOf("close start", "close done", "dose"), events)
    }

    @Test
    fun `a stuck link close is bounded`() = runTest {
        val r = rig()
        val failing = async {
            runCatching {
                r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup), release = { awaitCancellation() }) { error("subscribe failed") }
            }
        }
        runCurrent()
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + LinkScheduler.RELEASE_CAP_MS + 1)
        assertTrue(failing.await().exceptionOrNull() is IllegalStateException)
        assertFalse(r.scheduler.scanPaused.value)
    }

    @Test
    fun `an attempt cancelled while it only waited closes nothing`() = runTest {
        val r = rig()
        var released = 0
        val waiter = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup), release = { released++ }) {} }
        runCurrent()
        waiter.cancel()
        runCurrent()
        assertEquals(0, released)
        // Cancelled once it started: closed.
        val started = CompletableDeferred<Unit>()
        val holder = async {
            r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup), release = { released++ }) {
                started.complete(Unit)
                awaitCancellation()
            }
        }
        runCurrent()
        r.scheduler.sighted(cup.address)
        started.await()
        holder.cancel()
        runCurrent()
        assertEquals(1, released)
    }

    @Test
    fun `a sighting wait counts only while the physical scan runs`() = runTest {
        val r = rig()
        // Codex #1062b: after a scale released the slot, the start budget
        // kept the scan off and an awake DE1 was failed as unseen.
        val holder = CompletableDeferred<Unit>()
        val first = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { holder.await() } }
        runCurrent()
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        val de1Attempt = async { runCatching { r.scheduler.admit(sighted(LinkRole.DE1, de1)) { "linked" } } }
        runCurrent()
        r.scanRunning.value = false
        advanceTimeBy(5_000)
        holder.complete(Unit)
        first.await()
        // The scan may run again but the budget holds it off for 30 s.
        advanceTimeBy(30_000)
        assertTrue(de1Attempt.isActive, "not failed while the scanner was off")
        r.scanRunning.value = true
        runCurrent()
        advanceTimeBy(LinkScheduler.SIGHTING_WAIT_MS - 1_000)
        assertTrue(de1Attempt.isActive, "11 s of scanning so far")
        // It goes off again, and back on: only scanning time counts.
        r.scanRunning.value = false
        advanceTimeBy(10_000)
        r.scanRunning.value = true
        runCurrent()
        assertTrue(de1Attempt.isActive)
        advanceTimeBy(1_001)
        assertTrue(de1Attempt.await().exceptionOrNull() is DeviceNotSeenException)
    }

    @Test
    fun `a scan that never comes up is bounded by the scan start's wait`() = runTest {
        val r = rig()
        r.scanRunning.value = false
        val attempt = async { runCatching { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) {} } }
        advanceTimeBy(SharedScan.START_WAIT_MS - 1)
        assertTrue(attempt.isActive)
        advanceTimeBy(2)
        assertTrue(attempt.await().exceptionOrNull() is DeviceNotSeenException)
    }

    /** #1067: Nordic starts every background connect with a direct one, up to
     *  10 s, so one left running beside the DE1's connect shares the initiator
     *  with it. It is withdrawn, its link closed, and armed again after. */
    @Test
    fun `a background connect is withdrawn while another device holds the slot`() = runTest {
        val accessories = listOf(
            LinkRole.CUP_SCALE to cup, LinkRole.DOSE_SCALE to dose,
            LinkRole.GRINDER to grinder, LinkRole.THERMOMETER to thermometer,
        )
        for ((role, device) in accessories) {
            val r = rig()
            val events = mutableListOf<String>()
            val linked = CompletableDeferred<Unit>()
            val pending = async {
                r.scheduler.admit(LinkRequest(role, device, Admission.Pending), release = { events += "closed" }) {
                    events += "armed"
                    linked.await()
                }
            }
            runCurrent()
            val de1Done = CompletableDeferred<Unit>()
            val de1Attempt = async {
                r.scheduler.admit(sighted(LinkRole.DE1, de1)) {
                    events += "DE1"
                    de1Done.await()
                }
            }
            runCurrent()
            assertEquals(listOf("armed"), events, "$role: the DE1 only waits for a sighting")
            r.scheduler.sighted(de1.address)
            advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
            assertEquals(listOf("armed", "closed", "DE1"), events, "$role: closed before the DE1 connects")
            advanceTimeBy(5_000)
            assertEquals(3, events.size, "$role waits for the DE1")
            de1Done.complete(Unit)
            de1Attempt.await()
            runCurrent()
            assertEquals(listOf("armed", "closed", "DE1", "armed"), events, "$role: armed again")
            linked.complete(Unit)
            pending.await()
        }
    }

    /** #1154 review: the DE1 connects once the link it withdrew has closed.
     *  Nordic can take 500 ms; a close that never ends costs it 1 s. */
    @Test
    fun `an attempt waits for a withdrawn background connect to close, at most a second`() = runTest {
        for ((closeMs, expected) in listOf(500L to 500L, 60_000L to 1_000L)) {
            val r = rig()
            r.scanRunning.value = false // no scan pause to wait for
            runCurrent()
            val pending = async {
                r.scheduler.admit(LinkRequest(LinkRole.GRINDER, grinder, Admission.Pending), release = { delay(closeMs) }) {
                    awaitCancellation()
                }
            }
            runCurrent()
            val asked = currentTime
            var at = -1L
            val done = CompletableDeferred<Unit>()
            val de1Attempt = async {
                r.scheduler.admit(LinkRequest(LinkRole.DE1, de1, Admission.Direct(LinkScheduler.ATTEMPT_MS))) {
                    at = currentTime
                    done.await()
                }
            }
            advanceTimeBy(expected + 1)
            assertEquals(asked + expected, at, "closing takes $closeMs ms")
            pending.cancel()
            done.complete(Unit)
            de1Attempt.await()
            advanceTimeBy(LinkScheduler.RELEASE_CAP_MS)
            // With none left to close, it goes at once.
            val before = currentTime
            r.scheduler.admit(LinkRequest(LinkRole.DE1, de1, Admission.Direct(LinkScheduler.ATTEMPT_MS))) { at = currentTime }
            assertEquals(before, at)
        }
    }

    /** #1154 review: the slot is taken between the background connect's check
     *  and its start: it doesn't start. */
    @Test
    fun `a background connect doesn't start once another attempt has taken the slot`() = runTest {
        val r = rig()
        r.scanRunning.value = false
        runCurrent()
        val events = mutableListOf<String>()
        val pending = async {
            r.scheduler.admit(LinkRequest(LinkRole.GRINDER, grinder, Admission.Pending), release = { events += "closed" }) {
                events += "armed"
            }
        }
        val de1Attempt = async {
            r.scheduler.admit(LinkRequest(LinkRole.DE1, de1, Admission.Direct(LinkScheduler.ATTEMPT_MS))) {
                delay(1_000)
                events += "DE1"
            }
        }
        de1Attempt.await()
        pending.await()
        assertEquals(listOf("DE1", "armed"), events, "never started, so nothing to close")
    }

    /** #1154 review: the DE1 never waits for a background accessory's
     *  discovery, whether it asked before the accessory linked or after. The
     *  scan runs on, so it can be seen, and its turn withdraws the accessory. */
    @Test
    fun `the DE1 never waits for a background connect's discovery`() = runTest {
        for (de1First in listOf(true, false)) {
            val r = rig()
            val link = CompletableDeferred<Unit>()
            var released = 0
            val pending = async {
                r.scheduler.admit(LinkRequest(LinkRole.GRINDER, grinder, Admission.Pending), release = { released++ }) {
                    link.await()
                    currentCoroutineContext()[AdmittedLink]?.onLinkUp?.invoke()
                    awaitCancellation() // its discovery stalls
                }
            }
            runCurrent()
            if (!de1First) {
                link.complete(Unit)
                runCurrent()
                assertTrue(r.scheduler.scanPaused.value, "no DE1 waits: the grinder has the slot")
            }
            var at = -1L
            val done = CompletableDeferred<Unit>()
            val de1Attempt = async {
                r.scheduler.admit(sighted(LinkRole.DE1, de1)) {
                    at = currentTime
                    done.await()
                }
            }
            runCurrent()
            link.complete(Unit)
            runCurrent()
            assertFalse(r.scheduler.scanPaused.value, "the scan looks for the DE1")
            assertEquals(0, released, "the grinder's discovery goes on until then")
            advanceTimeBy(3_000)
            val seenAt = currentTime
            r.scheduler.sighted(de1.address)
            advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
            assertEquals(seenAt + LinkScheduler.PAUSE_MS, at)
            assertEquals(1, released)
            pending.cancel()
            done.complete(Unit)
            de1Attempt.await()
        }
    }

    /** #1067: a background connect that links takes the slot for its
     *  discovery and subscription, so no other accessory connects over them. */
    @Test
    fun `a background connect holds the slot from link-up`() = runTest {
        val r = rig()
        val link = CompletableDeferred<Unit>()
        val setUp = CompletableDeferred<Unit>()
        val pending = async {
            r.scheduler.admit(LinkRequest(LinkRole.GRINDER, grinder, Admission.Pending)) {
                link.await()
                currentCoroutineContext()[AdmittedLink]?.onLinkUp?.invoke()
                setUp.await()
                "subscribed"
            }
        }
        runCurrent()
        assertFalse(r.scheduler.scanPaused.value, "waiting for the device holds nothing")
        link.complete(Unit)
        runCurrent()
        assertTrue(r.scheduler.scanPaused.value, "the scan stops for its discovery")
        var cupRan = false
        val cupAttempt = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { cupRan = true } }
        runCurrent()
        r.scheduler.sighted(cup.address)
        advanceTimeBy(1_000)
        assertFalse(cupRan)
        setUp.complete(Unit)
        assertEquals("subscribed", pending.await())
        runCurrent()
        assertTrue(cupRan)
        cupAttempt.await()
        assertFalse(r.scheduler.scanPaused.value)
    }

    /** #1067: the link comes up just as the cup scale may go: the scale goes first. */
    @Test
    fun `a background connect that links leaves the slot to a device that can go`() = runTest {
        val r = rig()
        val cupAttempt = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { "linked" } }
        runCurrent()
        var links = 0
        val pending = async {
            r.scheduler.admit(LinkRequest(LinkRole.GRINDER, grinder, Admission.Pending)) {
                // Heard before its waiter wakes: the scale is next, no one holds the slot yet.
                if (links++ == 0) r.scheduler.sighted(cup.address)
                currentCoroutineContext()[AdmittedLink]?.onLinkUp?.invoke()
                delay(2_000)
            }
        }
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        assertTrue(cupAttempt.isCompleted)
        pending.await()
        assertEquals(2, links, "armed again after the scale")
    }

    /** #1067: a shot withdraws the grinder in its discovery, and the cup
     *  scale may connect while the shot runs. */
    @Test
    fun `a background connect withdrawn after link-up gives the slot back`() = runTest {
        val r = rig()
        val pending = async {
            r.scheduler.admit(LinkRequest(LinkRole.GRINDER, grinder, Admission.Pending)) {
                currentCoroutineContext()[AdmittedLink]?.onLinkUp?.invoke()
                awaitCancellation()
            }
        }
        runCurrent()
        assertTrue(r.scheduler.scanPaused.value)
        r.scheduler.setShotActive(true)
        var cupRan = false
        val cupAttempt = async { r.scheduler.admit(sighted(LinkRole.CUP_SCALE, cup)) { cupRan = true } }
        runCurrent()
        assertFalse(r.scheduler.scanPaused.value)
        r.scheduler.sighted(cup.address)
        advanceTimeBy(LinkScheduler.PAUSE_MS + 1)
        assertTrue(cupRan)
        cupAttempt.await()
        pending.cancel()
    }

    /** #1067: holding the slot, it is capped like any other attempt. */
    @Test
    fun `a background connect stuck after link-up gives the slot back`() = runTest {
        val r = rig()
        val events = mutableListOf<String>()
        val stuck = async {
            runCatching {
                r.scheduler.admit(
                    LinkRequest(LinkRole.CUP_SCALE, cup, Admission.Pending),
                    release = { delay(1_000); events += "closed" },
                ) {
                    delay(60_000) // waiting for the scale isn't capped
                    currentCoroutineContext()[AdmittedLink]?.onLinkUp?.invoke()
                    awaitCancellation()
                }
            }
        }
        advanceTimeBy(60_001)
        val next = async {
            r.scheduler.admit(LinkRequest(LinkRole.DOSE_SCALE, dose, Admission.Direct(LinkScheduler.ATTEMPT_MS))) { events += "dose" }
        }
        advanceTimeBy(LinkScheduler.ATTEMPT_MS)
        assertEquals(emptyList(), events)
        advanceTimeBy(1_000 + LinkScheduler.PAUSE_MS)
        next.await()
        assertEquals(listOf("closed", "dose"), events, "its link is closed before the next goes")
        assertTrue(stuck.await().exceptionOrNull() is BleLinkException)
    }

    @Test
    fun `a background connect that fails or is cancelled closes its link, for both scales`() = runTest {
        val r = rig()
        // Codex #1062b: a pending Bookoo linked but stuck in discovery kept
        // its GATT open, and Retry rejoined the stalled link.
        var released = 0
        val failing = runCatching {
            r.scheduler.admit(LinkRequest(LinkRole.CUP_SCALE, cup, Admission.Pending), release = { released++ }) {
                error("discovery failed")
            }
        }
        assertTrue(failing.exceptionOrNull() is IllegalStateException)
        assertEquals(1, released, "the cup scale's failed pending link is closed")
        for (role in listOf(LinkRole.CUP_SCALE, LinkRole.DOSE_SCALE)) {
            val device = if (role == LinkRole.CUP_SCALE) cup else dose
            val stuck = async {
                r.scheduler.admit(LinkRequest(role, device, Admission.Pending), release = { released++ }) { awaitCancellation() }
            }
            runCurrent()
            stuck.cancel() // Cancel, or the user's Retry abandoning it
            runCurrent()
        }
        assertEquals(3, released, "both scales' cancelled pending links are closed")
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
