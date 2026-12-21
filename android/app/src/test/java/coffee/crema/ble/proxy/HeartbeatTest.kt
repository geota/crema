package coffee.crema.ble.proxy

import coffee.crema.core.RelayKeys
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * AC-34, heartbeat: a hub that stops sending records (the probe relay still
 * answers WebSocket pings on each hop, so TCP looks alive) is closed by the
 * remote's core after 30 s without a record (`RECV_TIMEOUT_MS`), and the
 * remote goes back to reconnecting. WebSocket pings never count as liveness.
 *
 * The remote's link runs on a test scheduler, and its clock is the
 * scheduler's: the core's deadline timer and the clock it judges the silence
 * by both run on virtual time, so the 30 s pass at once and are measured
 * exactly however slow the machine is (#881). The sockets are real: what they
 * deliver is queued on the scheduler and run by [pump].
 */
@OptIn(ExperimentalCoroutinesApi::class)
class HeartbeatTest {

    @Test
    fun `a hub that goes silent behind live pings is dropped after 30 s`() {
        val remote = RelayKeys.generate()
        val rig = RelayRig().also { it.trust.pin(remote) }.start()
        val probe = WsRelayProbe(rig.port).start()
        val scheduler = TestCoroutineScheduler()
        val scope = CoroutineScope(SupervisorJob() + StandardTestDispatcher(scheduler))
        // A wall-clock-sized base: the core's resume takes a real timestamp.
        val base = System.currentTimeMillis()
        try {
            val welcomed = AtomicBoolean(false)
            val link = ReconnectingClientLink(probe.url, scope, remote, rig.hubKeys.publicKey(), clock = { base + scheduler.currentTime })
            ProxyTransport(link, scope, onWelcome = { _, _ -> welcomed.set(true) })
            // Virtual time stands still while the sockets talk: no deadline passes here.
            pump(scheduler, "welcomed") { welcomed.get() }
            assertEquals(LinkState.CONNECTED, link.state.value)

            probe.dropHubRecords = true
            // Whatever the hub sent before the drop is handled before the silence starts.
            pump(scheduler, "the last records") { true }
            val silentFrom = scheduler.currentTime
            while (link.state.value == LinkState.CONNECTED) {
                check(scheduler.currentTime - silentFrom < 40_000) { "still connected after 40 s of silence" }
                scheduler.advanceTimeBy(STEP_MS)
                pump(scheduler, "the step's work", rounds = 3) { true }
            }
            val silentMs = scheduler.currentTime - silentFrom
            assertEquals(LinkState.CONNECTING, link.state.value)
            // Not before 30 s; then the close itself (its socket close is capped at
            // 1 s, RelayWire.CLOSE_TIMEOUT_MS, on the same clock) and a step.
            assertTrue(silentMs in 30_000L..31_000L + STEP_MS, "dropped after 30 s of silence, was $silentMs ms")
        } finally {
            scope.cancel()
            probe.stop()
            rig.stop()
        }
    }

    /**
     * Run what is due on [scheduler] until [done] has held for [rounds]
     * rounds, so what the sockets deliver meanwhile (on their own threads, queued
     * on the scheduler) has run too. A real-time cap only against a hang.
     */
    private fun pump(scheduler: TestCoroutineScheduler, what: String, rounds: Int = QUIET_ROUNDS, done: () -> Boolean) {
        val deadline = System.nanoTime() + 20_000_000_000L
        var quiet = 0
        while (true) {
            scheduler.runCurrent()
            quiet = if (done()) quiet + 1 else 0
            if (quiet >= rounds) return
            check(System.nanoTime() < deadline) { "Timed out waiting for $what" }
            Thread.sleep(5) // sleep-ok: the poll interval
        }
    }

    private companion object {
        const val STEP_MS = 250L
        const val QUIET_ROUNDS = 100
    }
}
