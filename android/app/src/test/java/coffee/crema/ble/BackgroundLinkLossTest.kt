package coffee.crema.ble

import coffee.crema.ble.BleTransport.ConnState
import coffee.crema.ble.SimulatedDevice.Companion.INDICATE
import coffee.crema.ble.SimulatedDevice.Companion.NOTIFY
import coffee.crema.ble.SimulatedDevice.Companion.READ
import coffee.crema.ble.SimulatedDevice.Companion.WRITE
import coffee.crema.ble.SimulatedDevice.Companion.uuid16
import coffee.crema.diag.DiagLog
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Delay
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.InternalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.Runnable
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import no.nordicsemi.kotlin.ble.client.android.Peripheral
import no.nordicsemi.kotlin.ble.client.mock.MockServerScope
import no.nordicsemi.kotlin.ble.core.Permission
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLog
import org.robolectric.shadows.ShadowSystemClock
import java.time.Duration
import java.util.UUID
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.coroutines.CoroutineContext
import kotlin.test.assertEquals
import kotlin.test.assertFails
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotSame
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.uuid.Uuid

/**
 * A link the background connect made is lost: [NordicBleTransport] closes it
 * and says so once, as for a direct link. Android reconnects such a link by
 * itself and Nordic then never reports it disconnected, so the managers kept a
 * "connected" device that sent nothing more.
 *
 * [DirectLinkLossTest] runs the same on direct links.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class, sdk = [34])
@OptIn(ExperimentalCoroutinesApi::class, kotlin.uuid.ExperimentalUuidApi::class)
open class BackgroundLinkLossTest {
    /** The connect whose links are tested here. */
    internal open suspend fun linkUp(onLinkUp: () -> Unit = {}) = transport.connectWhenAvailable(handle, onLinkUp)

    private val data = uuid16("fff1")
    private val command = uuid16("fff2")
    internal val device = SimulatedDevice(
        "CA:FE:00:00:00:02", "Scale", uuid16("fff0"),
        mapOf(data to setOf(READ, NOTIFY), command to setOf(READ, WRITE)),
    )
    internal lateinit var transport: NordicBleTransport
    internal lateinit var handle: BleTransport.DeviceHandle
    internal val states = CopyOnWriteArrayList<ConnState>()
    private val received = CopyOnWriteArrayList<Byte>()

    @After fun tearDown() = SimulatedDevice.reset()

    /** Runs like [next], but keeps what is dispatched while [hold]ing: its
     *  threads' turn comes only at [release]. */
    @OptIn(InternalCoroutinesApi::class)
    private class Gate(private val next: CoroutineDispatcher) : CoroutineDispatcher(), Delay by (next as Delay) {
        private var held: MutableList<Pair<CoroutineContext, Runnable>>? = null
        private var holds: (CoroutineContext) -> Boolean = { true }

        /** Keep all, or only [what]. */
        fun hold(what: (CoroutineContext) -> Boolean = { true }) {
            held = mutableListOf()
            holds = what
        }

        fun release() = held.orEmpty().also { held = null }.forEach { (context, block) -> next.dispatch(context, block) }

        override fun dispatch(context: CoroutineContext, block: Runnable) {
            held?.takeIf { holds(context) }?.add(context to block) ?: next.dispatch(context, block)
        }
    }

    /** Where the transport's own work runs. */
    private lateinit var radio: Gate

    internal fun link(d: SimulatedDevice = device, test: suspend TestScope.() -> Unit) = runTest {
        // The transport reads Android's clock: it follows test time.
        backgroundScope.launch {
            while (true) {
                delay(5)
                ShadowSystemClock.advanceBy(Duration.ofMillis(5))
            }
        }
        radio = Gate(StandardTestDispatcher(testScheduler))
        SimulatedDevice.install(radio, d)
        transport = NordicBleTransport(RuntimeEnvironment.getApplication())
        try {
            handle = transport.resolveByAddress(d.address, d.name)!!
            backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { transport.connectionState(handle).collect { states += it } }
            test()
        } finally {
            transport.close()
        }
    }

    private fun TestScope.countWrites() {
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) {
            device.characteristic(command).writes.collect { received += it.value[0] }
        }
    }

    private suspend fun send(byte: Int) = withTimeout(5_000) {
        transport.write(handle, device.service, command, byteArrayOf(byte.toByte()))
    }

    private suspend fun lossIsSeen() = withTimeout(10_000) { while (ConnState.FAILED !in states) delay(1) }

    internal fun ends() = states.count { it == ConnState.FAILED || it == ConnState.DISCONNECTED }

    /** Connect in the background; [states] then starts at this link. */
    private suspend fun background() {
        linkUp()
        delay(1_000)
        assertEquals(ConnState.CONNECTED, states.last())
        states.clear()
    }

    @Test fun `a lost link is reported once, and never comes back by itself`() = link {
        background()
        device.leave()
        delay(3_000)
        device.comeBack()
        delay(60_000)
        assertEquals(listOf(ConnState.FAILED), states)
    }

    @Test fun `a link that drops with its device still near is reported once`() = link {
        background()
        val before = DiagLog.snapshot()
        device.spec.simulateDisconnection()
        delay(60_000)
        assertEquals(listOf(ConnState.FAILED), states)
        assertEquals(before, DiagLog.snapshot(), "its services ended with it, not by a change")
    }

    @Test fun `a drop just as the link comes up is one failed connect or one loss`() {
        for (after in listOf(0L, 5, 20, 40, 60, 80, 100, 150, 200, 300, 400, 600)) {
            states.clear()
            link {
                val connect = async { runCatching { linkUp() } }
                transport.connectionState(handle).let { s -> while (s.value != ConnState.CONNECTED) delay(1) }
                states.clear()
                delay(after)
                device.spec.simulateDisconnection()
                val result = withTimeout(60_000) { connect.await() }
                delay(30_000)
                if (states.isEmpty() || states.last() == ConnState.CONNECTED) {
                    // Too early to be noticed: Android's own link must then work.
                    assertTrue(result.isSuccess, "after $after ms: ${result.exceptionOrNull()}")
                    send(1)
                } else {
                    assertEquals(1, ends(), "after $after ms: $states")
                }
            }
        }
    }

    @Test fun `a link lost before its connect saw it up fails that connect`() = link {
        // Its own turn: the simulated radio loses a drop made as it tells of the link.
        backgroundScope.launch {
            transport.connectionState(handle).first { it == ConnState.CONNECTED }
            device.spec.simulateDisconnection()
        }
        assertFailsWith<BleLinkException> { withTimeout(10_000) { linkUp() } }
        delay(10_000)
        assertEquals(ConnState.FAILED, transport.connectionState(handle).value)
        assertEquals(1, states.count { it == ConnState.FAILED })
    }

    @Test fun `a disconnect after the close neither closes again nor delays the next connect`() = link {
        background()
        device.spec.simulateDisconnection()
        delay(5_000)
        val at = testScheduler.currentTime
        transport.disconnect(handle)
        assertEquals(at, testScheduler.currentTime)
        assertEquals(listOf(ConnState.FAILED, ConnState.DISCONNECTED), states)
        val up = CompletableDeferred<Long>()
        val connect = launch { linkUp { up.complete(testScheduler.currentTime) } }
        assertTrue(up.await() - at < 1_000, "the release gap began again")
        connect.join()
    }

    @Test fun `our own disconnect is not a loss`() = link {
        background()
        transport.disconnect(handle)
        delay(30_000)
        assertEquals(listOf(ConnState.DISCONNECTING, ConnState.DISCONNECTED), states)
    }

    @Test fun `a loss and our own disconnect together are reported once`() {
        for (after in listOf(0L, 1, 5, 20, 50, 100, 500)) {
            states.clear()
            link {
                background()
                device.spec.simulateDisconnection()
                delay(after)
                transport.disconnect(handle)
                val said = states.toList()
                delay(30_000)
                assertEquals(said, states, "after $after ms, said later")
                // Lost first, then let go: the second is the answer to our own call.
                assertTrue(said in listOf(listOf(ConnState.DISCONNECTING, ConnState.DISCONNECTED), listOf(ConnState.FAILED, ConnState.DISCONNECTED)), "after $after ms: $said")
            }
        }
    }

    @Test fun `closing the transport is not a loss`() = link {
        background()
        transport.close()
        delay(30_000)
        assertTrue(ConnState.FAILED !in states, "$states")
    }

    @Test fun `a connect right after the loss keeps its new link`() = link {
        for (again in listOf<suspend () -> Unit>({ transport.connect(handle) }, { transport.connectWhenAvailable(handle) {} })) {
            background()
            device.spec.simulateDisconnection()
            lossIsSeen()
            again()
            states.clear()
            delay(60_000)
            assertEquals(ConnState.CONNECTED, transport.connectionState(handle).value)
            assertEquals(emptyList(), states)
            send(1)
            transport.disconnect(handle)
            delay(2_000)
        }
    }

    @Test fun `a connect while the loss is being closed waits for that and keeps its new link`() {
        for (after in listOf(0L, 1, 5, 20, 50)) link {
            background()
            device.spec.simulateDisconnection()
            delay(after)
            withTimeout(30_000) { linkUp() }
            // At 0 the new connect takes the link over before its loss is heard.
            val end = if (after == 0L) ConnState.DISCONNECTED else ConnState.FAILED
            assertEquals(listOf(end, ConnState.CONNECTING, ConnState.CONNECTED), states, "after $after ms")
            delay(30_000)
            assertEquals(3, states.size, "after $after ms: $states")
            send(1)
        }
    }

    /** The next link's drop is noticed: it isn't an old one left unwatched. */
    private suspend fun aDropIsNoticed() {
        states.clear()
        device.leave()
        delay(5_000)
        device.comeBack()
        delay(30_000)
        assertEquals(1, ends(), "$states")
        assertFalse(device.spec.isConnected, "a client is still open")
    }

    @Test fun `a kick during discovery closes the background link, and the direct one is its own`() = link {
        val discovering = CompletableDeferred<Unit>()
        val connect = launch { linkUp { discovering.complete(Unit) } }
        discovering.await()
        connect.cancelAndJoin()
        assertFalse(device.spec.isConnected)
        assertEquals(ConnState.DISCONNECTED, states.last())
        transport.connect(handle)
        send(1)
        aDropIsNoticed()
    }

    @Test fun `a kick during the seed reads closes the background link, and the direct one is its own`() = link {
        val reading = CompletableDeferred<Unit>()
        val connect = launch {
            linkUp()
            reading.complete(Unit)
            transport.read(handle, device.service, data)
            awaitCancellation()
        }
        reading.await()
        connect.cancelAndJoin()
        val closed = async { while (device.spec.isConnected) delay(1) }
        transport.connect(handle)
        assertTrue(closed.isCompleted, "the direct connect joined the background link")
        send(1)
        aDropIsNoticed()
    }

    @Test fun `failed discovery fails the connect and leaves nothing open`() = link {
        device.failsDiscovery = true
        assertFails { withTimeout(20_000) { linkUp() } }
        assertFalse(device.spec.isConnected)
        delay(30_000)
        assertEquals(1, ends() - 1, "$states") // the first state is DISCONNECTED too
        device.failsDiscovery = false
        background()
        send(1)
    }

    @Test fun `a read, a write and a subscribe waiting on a link end with it, whatever ends it`() {
        for (end in listOf<suspend () -> Unit>({ device.spec.simulateDisconnection() }, { transport.disconnect(handle) })) link {
            val discovering = CompletableDeferred<Unit>()
            val connect = async { runCatching { linkUp { discovering.complete(Unit) } } }
            discovering.await()
            val waiting = listOf<suspend () -> Unit>(
                { transport.read(handle, device.service, data) },
                { transport.write(handle, device.service, command, byteArrayOf(1)) },
                { transport.writeStamped(handle, device.service, command, byteArrayOf(1)) },
                { transport.enableNotifications(handle, device.service, data) },
            ).map { async(start = CoroutineStart.UNDISPATCHED) { runCatching { it() } } }
            assertTrue(waiting.all { it.isActive })
            end()
            withTimeout(1_000) { waiting.forEach { assertIs<BleLinkException>(it.await().exceptionOrNull()) } }
            assertTrue(connect.await().isFailure)
        }
    }

    @Test fun `an operation admitted before the loss never reaches the next link`() {
        for (again in listOf<suspend () -> Unit>({ transport.connect(handle) }, { transport.connectWhenAvailable(handle) {} })) link {
            received.clear()
            countWrites()
            background()
            // One is with the radio, and the others wait for it: Nordic has
            // checked their characteristic by then, and doesn't again. Their
            // threads' turn comes only once the next link is up.
            val underWay = async(start = CoroutineStart.UNDISPATCHED) { runCatching { send(1) } }
            delay(1)
            val caller = Gate(StandardTestDispatcher(testScheduler))
            val write = async(caller) { runCatching { send(2) } }
            val read = async(caller) { runCatching { transport.read(handle, device.service, data) } }
            // A Stop, whose acknowledgement the core is told.
            val stop = async(caller) { runCatching { transport.writeStamped(handle, device.service, command, byteArrayOf(4)) } }
            delay(1)
            assertTrue(listOf(underWay, write, read, stop).all { it.isActive }, "nothing waits")
            caller.hold()
            device.spec.simulateDisconnection()
            lossIsSeen()
            received.clear() // the one under way may have arrived on its own link
            withTimeout(60_000) { again() } // or an operation still waits
            caller.release()
            for (it in listOf(underWay, write, read, stop)) {
                assertTrue(assertIs<LinkEndedException>(it.await().exceptionOrNull()).mayHaveArrived)
            }
            send(3)
            assertEquals(listOf<Byte>(3), received)
        }
    }

    /** Android reconnects a background link's client by itself, before our
     *  close of it had its turn. */
    @Test open fun `an operation waiting for the radio ends before Android's own reconnect`() = link {
        val writes = CopyOnWriteArrayList<List<Byte>>()
        device.onEveryWrite { writes += it }
        background()
        val underWay = async(start = CoroutineStart.UNDISPATCHED) { runCatching { send(1) } }
        delay(1)
        val caller = Gate(StandardTestDispatcher(testScheduler))
        val write = async(caller) { runCatching { send(2) } }
        val subscribe = async(caller) { runCatching { transport.observe(handle, device.service, data).collect {} } }
        delay(1)
        assertTrue(listOf(underWay, write, subscribe).all { it.isActive }, "nothing waits")
        caller.hold()
        val link = transport.currentLink(handle)
        radio.hold { context -> closing()?.let { it === context[Job] } == true }
        try {
            device.spec.simulateDisconnection()
            link.over.join() // told only once it is closed
            withTimeout(10_000) { while (!device.spec.isConnected) delay(1) }
            delay(1_000)
            writes.clear()
        } finally {
            caller.release()
        }
        delay(1_000)
        val ended = subscribe.isCompleted
        subscribe.cancelAndJoin() // still running, it would outlive a failed check
        assertEquals(emptyList(), writes)
        assertIs<LinkEndedException>(write.await().exceptionOrNull())
        assertTrue(ended)
        assertTrue(device.spec.isConnected, "our close came first")
        radio.release()
        delay(1_000)
        assertFalse(device.spec.isConnected)
    }

    /** The close of the device's last link. */
    private fun closing(): Any? {
        val record = NordicBleTransport::class.java.declaredMethods.single { it.name == "record" }.apply { isAccessible = true }.invoke(transport, handle)
        return record.javaClass.getDeclaredField("closing").apply { isAccessible = true }.get(record)
    }

    @Test fun `a subscription still being set up ends with its link`() {
        for (again in listOf<suspend () -> Unit>({ transport.connect(handle) }, { transport.connectWhenAvailable(handle) {} })) link {
            val writes = CopyOnWriteArrayList<List<Byte>>()
            device.onEveryWrite { writes += it }
            background()
            val underWay = async(start = CoroutineStart.UNDISPATCHED) { runCatching { send(1) } }
            delay(1)
            // It found its characteristic, and waits to turn notifications on.
            val caller = Gate(StandardTestDispatcher(testScheduler))
            val subscribe = async(caller) { runCatching { transport.observe(handle, device.service, data).collect {} } }
            delay(1)
            assertTrue(underWay.isActive && subscribe.isActive, "nothing waits")
            caller.hold()
            try {
                device.spec.simulateDisconnection()
                lossIsSeen()
                again()
                writes.clear()
            } finally {
                caller.release()
            }
            delay(1_000)
            val ended = subscribe.isCompleted
            subscribe.cancelAndJoin() // still running, it would outlive a failed check
            assertEquals(emptyList(), writes)
            assertTrue(ended)
            send(3)
        }
    }

    @Test fun `a connection priority request ends with its link`() = link {
        background()
        val first = transport.currentLink(handle)
        val busy = async(start = CoroutineStart.UNDISPATCHED) { runCatching { send(1) } }
        val caller = Gate(StandardTestDispatcher(testScheduler))
        val asked = async(caller) { transport.requestConnectionPriority(handle, true) }
        delay(1)
        assertTrue(busy.isActive && asked.isActive, "nothing waits")
        caller.hold()
        try {
            device.spec.simulateDisconnection()
            lossIsSeen()
            linkUp()
        } finally {
            caller.release()
        }
        asked.await()
        fun notApplied() = ShadowLog.getLogsForTag("NordicBleTransport").map { it.msg }.filter { "priority HIGH" in it }
        assertTrue(notApplied().single().endsWith("its connection ended"), "${notApplied()}")
        withContext(first) { transport.requestConnectionPriority(handle, true) }
        assertEquals(1, notApplied().size, "asked again, on the next link")
        send(1)
    }

    @Test fun `what began on a link never reaches the next one, however late it writes`() = link {
        countWrites()
        assertFailsWith<LinkEndedException> { send(1) } // no link yet: it doesn't wait for one
        val early = transport.currentLink(handle)
        linkUp()
        assertFailsWith<LinkEndedException> { withContext(early) { send(1) } }
        states.clear()
        val first = transport.currentLink(handle)
        val turn = CompletableDeferred<Unit>()
        val late = async(first, CoroutineStart.UNDISPATCHED) {
            runCatching {
                turn.await()
                send(2)
            }
        }
        val subscribe = transport.observe(handle, device.service, data)
        device.spec.simulateDisconnection()
        lossIsSeen()
        linkUp()
        turn.complete(Unit)
        assertIs<LinkEndedException>(late.await().exceptionOrNull())
        assertFailsWith<LinkEndedException> { subscribe.first() }
        send(3)
        assertEquals(listOf<Byte>(3), received)
    }

    @Test fun `a disconnect meant for one link leaves the next one up`() = link {
        background()
        val first = transport.currentLink(handle)
        device.spec.simulateDisconnection()
        lossIsSeen()
        linkUp()
        states.clear()
        withContext(first) { transport.disconnect(handle) }
        delay(10_000)
        assertEquals(emptyList(), states)
        send(1)
    }

    /** #864: only a write that the device answers proves anything. */
    @Test fun `a stamped write says when the device acknowledged it, if it does`() {
        val silent = uuid16("fff3")
        val both = SimulatedDevice(
            "CA:FE:00:00:00:03", "Both", uuid16("fff0"),
            mapOf(command to setOf(WRITE, SimulatedDevice.WRITE_NO_RESPONSE), silent to setOf(SimulatedDevice.WRITE_NO_RESPONSE)),
        )
        link(both) {
            transport.connect(handle)
            val before = android.os.SystemClock.elapsedRealtime()
            val at = transport.writeStamped(handle, both.service, command, byteArrayOf(2))
            assertTrue(at != null && at in before..android.os.SystemClock.elapsedRealtime(), "$at")
            assertEquals(null, transport.writeStamped(handle, both.service, silent, byteArrayOf(2)))
        }
    }

    @Test fun `an old link's late loss doesn't touch its replacement`() = link {
        background()
        // The drop has happened, but the transport hasn't looked yet when the
        // new connect takes over.
        radio.hold()
        device.spec.simulateDisconnection()
        val next = async(start = CoroutineStart.UNDISPATCHED) { linkUp() }
        radio.release()
        next.await()
        delay(30_000)
        assertEquals(1, ends(), "$states")
        assertEquals(ConnState.CONNECTED, states.last())
        send(1)
        aDropIsNoticed()
    }

    @Test fun `an old watch already past its check can't end the replacement`() = link {
        // On another thread the old watch may be about to end its link just as
        // the new one takes over: the call it then makes, made here by hand.
        fun private(name: String) = NordicBleTransport::class.java.declaredMethods.single { it.name == name }.apply { isAccessible = true }
        fun current(): Any? = private("record").invoke(transport, handle).let { r ->
            r.javaClass.getDeclaredField("current").apply { isAccessible = true }.get(r)
        }
        background()
        val old = current()
        linkUp()
        assertNotSame(old, current())
        states.clear()
        val lost = Class.forName("coffee.crema.ble.NordicBleTransport\$LinkEnd").enumConstants.single { (it as Enum<*>).name == "LOST" }
        private("retire").invoke(transport, handle, old, lost)
        delay(30_000)
        assertEquals(emptyList(), states)
        send(1)
    }

    @Test fun `cycles of every ending leave no job, listener or client`() = link {
        val scope = NordicBleTransport::class.java.getDeclaredField("scope").apply { isAccessible = true }.get(transport) as CoroutineScope
        fun jobs(job: Job = scope.coroutineContext[Job]!!): Int = job.children.sumOf { 1 + jobs(it) }
        suspend fun cycle() {
            background()
            device.spec.simulateDisconnection()
            delay(3_000)
            background()
            transport.disconnect(handle)
            assertFails { linkUp { device.spec.simulateDisconnection() } } // during discovery
            device.leave()
            val waits = launch { linkUp() }
            delay(1_000)
            waits.cancelAndJoin()
            device.comeBack()
            background()
            transport.connect(handle) // takes over
            transport.disconnect(handle)
            delay(3_000)
        }
        cycle()
        val after1 = jobs()
        repeat(4) { cycle() }
        assertEquals(after1, jobs())
        assertFalse(device.spec.isConnected)
        // Each link was closed by one disconnect (it follows this line).
        val closed = ShadowLog.getLogsForTag("NordicBleTransport").mapNotNull { Regex("link (\\d+) ended").find(it.msg)?.groupValues?.get(1)?.toInt() }
        assertTrue(closed.size >= 20, "$closed")
        assertEquals(closed.distinct(), closed)
    }

    @Test open fun `an absent device is no loss`() = link {
        device.leave()
        val connect = async { linkUp() }
        delay(600_000)
        assertTrue(connect.isActive)
        assertEquals(0, states.drop(1).count { it != ConnState.CONNECTING }, "$states")
        device.comeBack()
        withTimeout(10_000) { connect.await() }
        assertEquals(ConnState.CONNECTED, transport.connectionState(handle).value)
    }

    @Test fun `withdrawing the background connect is not a loss`() = link {
        device.leave()
        val connect = launch { linkUp() }
        delay(5_000)
        states.clear()
        connect.cancelAndJoin()
        delay(5_000)
        assertEquals(listOf(ConnState.DISCONNECTED), states)
    }

    @Test fun `nothing meant for the lost link goes out on the next one`() = link {
        countWrites()
        background()
        send(1)
        // One write under way as the link drops, and more until the next is up:
        // a stop's retry comes 500 ms after the first try.
        val late = async(start = CoroutineStart.UNDISPATCHED) { runCatching { send(2) } }
        delay(1)
        assertTrue(late.isActive)
        device.spec.simulateDisconnection()
        lossIsSeen()
        received.clear() // the one under way may have arrived on its own link
        val next = async { transport.connect(handle) }
        assertTrue(late.await().isFailure)
        while (!next.isCompleted) {
            val at = testScheduler.currentTime
            val waiting = async(start = CoroutineStart.UNDISPATCHED) { runCatching { send(3) } }
            if (!next.isCompleted) assertFailsWith<BleLinkException> { waiting.await().getOrThrow() }
            assertEquals(at, testScheduler.currentTime, "a write waited")
            delay(100)
        }
        next.await()
        send(4)
        assertEquals(listOf<Byte>(4), received)
    }

    /** Before anything else runs: Android may reconnect the same client. */
    @Test fun `a link has ended by the time its drop is told`() = link {
        background()
        val link = transport.currentLink(handle)
        val peripheral = link.javaClass.getDeclaredField("peripheral").apply { isAccessible = true }.get(link) as Peripheral
        val ended = CompletableDeferred<Boolean>()
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { peripheral.disconnections.collect { ended.complete(link.ended) } }
        device.spec.simulateDisconnection()
        assertTrue(withTimeout(10_000) { ended.await() })
    }

    private fun MockServerScope.service1801() = Service(Uuid.parse(uuid16("1801").toString())) {
        Characteristic(Uuid.parse(uuid16("2a05").toString()), setOf(INDICATE, READ), setOf(Permission.READ))
    }

    /** Nordic ends every subscription then; a new link starts them again. */
    @Test fun `a device that changes its services ends the link`() {
        // The simulated radio tells of a change only with this characteristic.
        val d = SimulatedDevice("CA:FE:00:00:00:05", "Scale", uuid16("1801"), mapOf(uuid16("2a05") to setOf(INDICATE)))
        link(d) {
            background()
            val link = transport.currentLink(handle)
            d.spec.simulateServiceChange { service1801() }
            lossIsSeen()
            delay(5_000)
            assertTrue(link.ended)
            assertEquals(listOf(ConnState.FAILED), states)
            assertFalse(d.spec.isConnected)
            assertTrue(DiagLog.snapshot().last().endsWith("Scale changed its services while connected: reconnecting"))
        }
    }

    @Test fun `a change of services during discovery is found by it, and ends no link`() {
        val d = SimulatedDevice("CA:FE:00:00:00:06", "Scale", uuid16("1801"), mapOf(uuid16("2a05") to setOf(INDICATE)))
        for (after in listOf(0L, 50, 100)) link(d) {
            var changes = 0
            d.onDiscovery = {
                if (changes++ == 0) backgroundScope.launch {
                    delay(after)
                    d.spec.simulateServiceChange { service1801(); Service(Uuid.parse(uuid16("180f").toString())) {} }
                }
            }
            linkUp()
            val link = transport.currentLink(handle)
            assertTrue(uuid16("180f").toString() in transport.discoveredServices(handle), "after $after ms")
            delay(30_000)
            assertFalse(link.ended)
            assertSame(link, transport.currentLink(handle))
        }
    }

    @Test fun `a value names the link it came on`() = link {
        background()
        val link = transport.currentLink(handle)
        val value = async { transport.observe(handle, device.service, data).first() }
        delay(500)
        device.notify(data, byteArrayOf(7))
        assertSame(link, withTimeout(1_000) { value.await() }.link)
        assertFalse(link.ended)
    }

    @Test fun `a subscription and a waiting subscribe end with the lost link`() = link {
        background()
        val running = async { runCatching { transport.observe(handle, device.service, data).collect {} } }
        delay(500)
        device.spec.simulateDisconnection()
        val waiting = async { runCatching { transport.enableNotifications(handle, device.service, data) } }
        withTimeout(1_000) {
            running.await()
            assertTrue(waiting.await().isFailure)
        }
    }

    private fun comesBack(d: SimulatedDevice, notify: UUID) = link(d) {
        val values = CopyOnWriteArrayList<Byte>()
        backgroundScope.launch { while (true) { delay(200); d.notify(notify, byteArrayOf(7)) } }
        suspend fun subscribed() = backgroundScope.launch { runCatching { transport.observe(handle, d.service, notify).collect { values += it.data[0] } } }
        background()
        subscribed()
        delay(2_000)
        assertTrue(values.size > 5, "$values")
        d.leave()
        delay(3_000)
        d.comeBack()
        assertEquals(listOf(ConnState.FAILED), states)
        transport.connect(handle)
        values.clear()
        subscribed()
        delay(2_000)
        assertTrue(values.size > 5, "$values")
    }

    @Test fun `the grinder's lost link is reported and its data returns`() = comesBack(
        SimulatedDevice(
            "CA:FE:00:00:00:03", FakeGrinder.NAME, UUID.fromString(FakeGrinder.SERVICE),
            mapOf(UUID.fromString(FakeGrinder.RX) to setOf(WRITE), UUID.fromString(FakeGrinder.TX) to setOf(NOTIFY)),
        ),
        UUID.fromString(FakeGrinder.TX),
    )

    @Test fun `the thermometer's lost link is reported and its data returns`() = comesBack(
        SimulatedDevice(
            "CA:FE:00:00:00:04", "Decent Temp 01", UUID.fromString(FakeThermometer.DECENT_SERVICE),
            mapOf(UUID.fromString(FakeThermometer.DECENT_NOTIFY) to setOf(NOTIFY)),
        ),
        UUID.fromString(FakeThermometer.DECENT_NOTIFY),
    )
}

/** The rules for a lost link, on the links of a direct connect. */
class DirectLinkLossTest : BackgroundLinkLossTest() {
    override suspend fun linkUp(onLinkUp: () -> Unit) = transport.connect(handle, onLinkUp)

    /** It doesn't: a direct link's client stays disconnected. */
    @Test override fun `an operation waiting for the radio ends before Android's own reconnect`() = Unit

    /** Unlike the background connect, it doesn't wait for the device. */
    @Test override fun `an absent device is no loss`() = link {
        device.leave()
        assertFailsWith<BleLinkException> { linkUp() }
        delay(30_000)
        assertEquals(1, ends() - 1, "$states") // the first state is DISCONNECTED too
    }
}
