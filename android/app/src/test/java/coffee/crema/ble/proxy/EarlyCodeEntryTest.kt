package coffee.crema.ble.proxy

import coffee.crema.core.RelayKeys
import coffee.crema.net.HttpClients
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import kotlin.test.Test
import kotlin.test.assertTrue

/**
 * The hub's code dialog opens at the remote's ClientHello; the remote's
 * PAKE_A follows a moment later, and the core takes the code only once it is
 * in. A code entered (or pasted) in that moment waits for PAKE_A instead of
 * being dropped, so the pairing completes. Seen as a CI flake: a code entered
 * at once was refused (InvalidState) and the attempt hung.
 *
 * #732: the remote's PAKE_A is held on a latch the test releases, never on a
 * sleep, so "the code came first" holds however slow the machine is. Where
 * the code must not expire, the hub's PAKE_A wait is longer than any slow
 * machine; where its expiry is the point, the bound on the drop is generous.
 */
class EarlyCodeEntryTest {

    /** Holds the remote's PAKE_A at the probe until [release]. */
    private class PakeAHold {
        private val latch = CountDownLatch(1)

        fun release() = latch.countDown()

        val tamper: (Int, WsRelayProbe.Msg) -> List<WsRelayProbe.Msg> = { _, m ->
            // Bounded, so a failed test can't park the probe for good.
            if (!m.text && m.bytes[0] == KIND_PAKE_A) latch.await(60, TimeUnit.SECONDS)
            listOf(m)
        }
    }

    @Test
    fun `a code entered before the remote's PAKE_A waits for it and pairs`() {
        val rig = RelayRig(pakeAWaitMs = LONG_WAIT_MS).start()
        val probe = WsRelayProbe(rig.port).start()
        val hold = PakeAHold()
        val client = HttpClients.webSocketClient()
        try {
            probe.tamper = hold.tamper
            val keys = RelayKeys.generate()
            val stored = mutableListOf<String>()
            val dialer = PairingDialer(probe.url, "Kitchen tablet", keys, "Phone", rig.scope, storePin = { id, _, _ -> stored += id; true }, client = client)
            rig.trust.gate.open(System.currentTimeMillis().toULong())
            dialer.start()
            runBlocking {
                eventually(what = "the request") { rig.trust.requests.isNotEmpty() }
                // The remote shows the code at AWAITING_CODE; its PAKE_A is held.
                eventually(what = "the code") { dialer.state.value is PairingState.ShowCode }
                val code = (dialer.state.value as PairingState.ShowCode).code
                val request = rig.trust.requests.last()
                assertTrue(request.enterCode(code, canControl = true), "the early code is held")
                assertTrue(request.holdsPendingCode, "it waits for PAKE_A")
                hold.release()
                eventually(what = "paired") { dialer.state.value is PairingState.Paired }
            }
            assertTrue(stored.isNotEmpty())
            assertTrue(rig.trust.remotes.containsKey(keys.deviceId()))
        } finally {
            hold.release()
            probe.stop()
            rig.stop()
            client.close()
        }
    }

    /** #1015: PAKE_A came in after the core refused the early code and before
     *  the code was held. Nothing more followed, so the code waited in vain. */
    @Test
    fun `a PAKE_A that lands just before the code is held still pairs`() {
        val rig = RelayRig(pakeAWaitMs = LONG_WAIT_MS).start()
        val probe = WsRelayProbe(rig.port).start()
        val hold = PakeAHold()
        val client = HttpClients.webSocketClient()
        try {
            probe.tamper = hold.tamper
            val dialer = PairingDialer(probe.url, "Kitchen tablet", RelayKeys.generate(), "Phone", rig.scope, storePin = { _, _, _ -> true }, client = client)
            rig.trust.gate.open(System.currentTimeMillis().toULong())
            dialer.start()
            runBlocking {
                eventually(what = "the code") { dialer.state.value is PairingState.ShowCode && rig.trust.requests.isNotEmpty() }
                val request = rig.trust.requests.last()
                var raced = false
                request.beforeHold {
                    val sent = probe.sentToHub.get()
                    hold.release()
                    eventually(what = "PAKE_A forwarded") { probe.sentToHub.get() > sent }
                    // The hub handles it now. On a machine too slow for this the
                    // test passes without the race; it never fails for it.
                    kotlinx.coroutines.delay(500)
                    raced = true
                }
                assertTrue(request.enterCode((dialer.state.value as PairingState.ShowCode).code, canControl = true))
                assertTrue(raced, "the code was early")
                eventually(what = "paired") { dialer.state.value is PairingState.Paired }
            }
        } finally {
            hold.release()
            probe.stop()
            rig.stop()
            client.close()
        }
    }

    /** A pending code is dropped when the hub user cancels, and never applied
     *  once the remote's PAKE_A arrives. */
    @Test
    fun `a pending code is dropped on cancel and never applied`() {
        val rig = RelayRig(pakeAWaitMs = LONG_WAIT_MS).start()
        val probe = WsRelayProbe(rig.port).start()
        val hold = PakeAHold()
        val client = HttpClients.webSocketClient()
        try {
            probe.tamper = hold.tamper
            val keys = RelayKeys.generate()
            val dialer = PairingDialer(probe.url, "Kitchen tablet", keys, "Phone", rig.scope, storePin = { _, _, _ -> true }, client = client, maxAttempts = 1)
            rig.trust.gate.open(System.currentTimeMillis().toULong())
            dialer.start()
            runBlocking {
                eventually(what = "the code") { dialer.state.value is PairingState.ShowCode && rig.trust.requests.isNotEmpty() }
                val request = rig.trust.requests.last()
                val code = (dialer.state.value as PairingState.ShowCode).code
                assertTrue(request.enterCode(code, canControl = true), "held for PAKE_A")
                assertTrue(request.holdsPendingCode)
                request.cancel()
                assertTrue(!request.holdsPendingCode, "cancel drops it")
                eventually(what = "the outcome") { dialer.state.value !is PairingState.ShowCode && dialer.state.value !is PairingState.Waiting }
                // PAKE_A lands after the cancel (or the hub has already closed
                // the connection): still nothing applied.
                val sent = probe.sentToHub.get()
                hold.release()
                eventually(what = "PAKE_A forwarded, or the connection over") { probe.sentToHub.get() > sent || probe.ended.get() > 0 }
                // Its handling, if the hub got it, is the next thing on that connection.
                kotlinx.coroutines.delay(300)
            }
            assertTrue(dialer.state.value !is PairingState.Paired, "${dialer.state.value}")
            assertTrue(rig.trust.paired.isEmpty() && !rig.trust.remotes.containsKey(keys.deviceId()), "nothing paired")
            assertTrue(!rig.trust.requests.last().holdsPendingCode)
        } finally {
            hold.release()
            probe.stop()
            rig.stop()
            client.close()
        }
    }

    /** No PAKE_A within the wait: the pending code is dropped (refused as before). */
    @Test
    fun `a pending code with no PAKE_A is dropped after the wait`() {
        val rig = RelayRig().start()
        val probe = WsRelayProbe(rig.port).start()
        val client = HttpClients.webSocketClient()
        try {
            // PAKE_A never reaches the hub.
            probe.tamper = { _, m -> if (!m.text && m.bytes[0] == KIND_PAKE_A) emptyList() else listOf(m) }
            val dialer = PairingDialer(probe.url, "Kitchen tablet", RelayKeys.generate(), "Phone", rig.scope, storePin = { _, _, _ -> true }, client = client, maxAttempts = 1)
            rig.trust.gate.open(System.currentTimeMillis().toULong())
            dialer.start()
            runBlocking {
                eventually(what = "the code") { dialer.state.value is PairingState.ShowCode && rig.trust.requests.isNotEmpty() }
                val request = rig.trust.requests.last()
                assertTrue(request.enterCode((dialer.state.value as PairingState.ShowCode).code, canControl = true))
                assertTrue(request.holdsPendingCode)
                // The real wait (2 s); the bound only fails a drop that never comes.
                eventually(what = "dropped") { !request.holdsPendingCode }
            }
            assertTrue(rig.trust.paired.isEmpty())
        } finally {
            probe.stop()
            rig.stop()
            client.close()
        }
    }

    private companion object {
        /** The relay envelope kind of the remote's PAKE_A (spec §4.3). */
        const val KIND_PAKE_A: Byte = 0x20

        /** A PAKE_A wait no slow machine outlasts: the held code mustn't expire. */
        const val LONG_WAIT_MS = 120_000L
    }
}
