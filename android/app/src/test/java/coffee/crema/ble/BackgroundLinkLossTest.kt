package coffee.crema.ble

import coffee.crema.ble.BleTransport.ConnState
import coffee.crema.ble.SimulatedDevice.Companion.NOTIFY
import coffee.crema.ble.SimulatedDevice.Companion.READ
import coffee.crema.ble.SimulatedDevice.Companion.WRITE
import coffee.crema.ble.SimulatedDevice.Companion.uuid16
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSystemClock
import java.time.Duration
import java.util.UUID
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue

/**
 * A link the background connect made is lost: [NordicBleTransport] closes it
 * and says so once, as for a direct link. Android reconnects such a link by
 * itself and Nordic then never reports it disconnected, so the managers kept a
 * "connected" device that sent nothing more.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class, sdk = [34])
@OptIn(ExperimentalCoroutinesApi::class)
class BackgroundLinkLossTest {
    private val data = uuid16("fff1")
    private val command = uuid16("fff2")
    private val device = SimulatedDevice(
        "CA:FE:00:00:00:02", "Scale", uuid16("fff0"),
        mapOf(data to setOf(READ, NOTIFY), command to setOf(READ, WRITE)),
    )
    private lateinit var transport: NordicBleTransport
    private lateinit var handle: BleTransport.DeviceHandle
    private val states = CopyOnWriteArrayList<ConnState>()
    private val received = CopyOnWriteArrayList<Byte>()

    @After fun tearDown() = SimulatedDevice.reset()

    private fun link(d: SimulatedDevice = device, test: suspend TestScope.() -> Unit) = runTest {
        // The transport reads Android's clock: it follows test time.
        backgroundScope.launch {
            while (true) {
                delay(5)
                ShadowSystemClock.advanceBy(Duration.ofMillis(5))
            }
        }
        SimulatedDevice.install(StandardTestDispatcher(testScheduler), d)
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

    private fun ends() = states.count { it == ConnState.FAILED || it == ConnState.DISCONNECTED }

    /** Connect in the background; [states] then starts at this link. */
    private suspend fun background() {
        transport.connectWhenAvailable(handle) {}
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
        device.spec.simulateDisconnection()
        delay(60_000)
        assertEquals(listOf(ConnState.FAILED), states)
    }

    @Test fun `a drop just as the link comes up is one failed connect or one loss`() {
        for (after in listOf(0L, 5, 20, 40, 60, 80, 100, 150, 200, 300, 400, 600)) {
            states.clear()
            link {
                val connect = async { runCatching { transport.connectWhenAvailable(handle) {} } }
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
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) {
            transport.connectionState(handle).first { it == ConnState.CONNECTED }
            device.spec.simulateDisconnection()
        }
        assertFailsWith<BleLinkException> { withTimeout(10_000) { transport.connectWhenAvailable(handle) {} } }
        delay(10_000)
        assertEquals(ConnState.FAILED, transport.connectionState(handle).value)
        assertEquals(1, states.count { it == ConnState.FAILED })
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
                assertTrue(ends() == 1 || said.indexOf(ConnState.FAILED) in 0 until said.indexOf(ConnState.DISCONNECTING), "after $after ms: $said")
                assertEquals(ConnState.DISCONNECTED, states.last())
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
            while (ConnState.FAILED !in states) delay(1)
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

    @Test fun `a connect while the loss is being closed keeps its new link or fails, and never both`() {
        var kept = 0
        for (after in listOf(0L, 1, 5, 20, 50)) link {
            background()
            device.spec.simulateDisconnection()
            delay(after)
            val connect = runCatching { withTimeout(30_000) { transport.connectWhenAvailable(handle) {} } }
            assertEquals(1, ends(), "after $after ms: $states")
            delay(30_000)
            val up = transport.connectionState(handle).value == ConnState.CONNECTED
            assertEquals(connect.isSuccess, up, "after $after ms: $states")
            if (up) {
                send(1)
                kept++
            }
        }
        assertTrue(kept >= 4, "kept $kept")
    }

    @Test fun `the first background connect waits, and an absent device is no loss`() = link {
        device.leave()
        val connect = async { transport.connectWhenAvailable(handle) {} }
        delay(600_000)
        assertTrue(connect.isActive)
        assertEquals(0, states.drop(1).count { it != ConnState.CONNECTING }, "$states")
        device.comeBack()
        withTimeout(10_000) { connect.await() }
        assertEquals(ConnState.CONNECTED, transport.connectionState(handle).value)
    }

    @Test fun `withdrawing the background connect is not a loss`() = link {
        device.leave()
        val connect = launch { transport.connectWhenAvailable(handle) {} }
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
        val drop = CompletableDeferred<Unit>()
        // One write under way as the link drops, and more until the next is up:
        // a stop's retry comes 500 ms after the first try.
        val late = async {
            drop.await()
            runCatching { send(2) }
        }
        device.spec.simulateDisconnection()
        drop.complete(Unit)
        while (ConnState.FAILED !in states) delay(1)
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
        assertEquals(listOf<Byte>(1, 4), received)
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
