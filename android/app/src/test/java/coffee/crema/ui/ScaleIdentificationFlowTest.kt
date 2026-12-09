package coffee.crema.ui

import coffee.crema.ble.BleTransport
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.ScaleRole
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue

internal class IdentificationProbeFixture(address: String = "AA:BB:CC:DD:EE:02") : ScaleIdentificationProbe {
    private class Handle(override val address: String, override val name: String) : BleTransport.DeviceHandle
    override val match = BleTransport.ScanMatch(Handle(address, "BOOKOO_SC"), "BOOKOO_SC")
    override val weight = MutableStateFlow<Float?>(null)
    override val state = MutableStateFlow(ScaleBleManager.State.READY)
    val released = CompletableDeferred<Boolean>()
    var releaseStarted = false
    override suspend fun release(): Boolean {
        releaseStarted = true
        return released.await()
    }
    override fun close() { released.complete(false) }
}

@OptIn(ExperimentalCoroutinesApi::class)
class ScaleIdentificationFlowTest {
    @Test fun `identification readings remain provisional and confirmation waits for exact release`() = runTest {
        val probe = IdentificationProbeFixture()
        val attached = mutableListOf<Pair<ScaleRole, BleTransport.ScanMatch>>()
        val flow = ScaleIdentificationFlow(this, { _, _ -> true }, { role, match -> attached += role to match; true }, { error("unavailable") })
        assertTrue(flow.begin(ScaleRole.Dose, "AA:01", "BOOKOO_SC") { probe })
        val choice = flow.state.value!!
        flow.confirm(choice) // no reading yet
        probe.weight.value = 21f
        runCurrent()
        assertEquals(21f, flow.weight.value)
        assertTrue(attached.isEmpty())
        flow.confirm(choice)
        assertNull(flow.state.value, "confirmation must dismiss the modal immediately")
        assertTrue(flow.pending)
        runCurrent()
        assertTrue(probe.releaseStarted)
        assertTrue(attached.isEmpty())
        probe.released.complete(true)
        runCurrent()
        assertEquals(ScaleRole.Dose, attached.single().first)
        assertSame(probe.match, attached.single().second)
        assertFalse(flow.pending)
    }

    @Test fun `busy cancellation revokes hidden attachment even if machine is idle again before release`() = runTest {
        val probe = IdentificationProbeFixture()
        val flow = ScaleIdentificationFlow(this, { _, _ -> true }, { _, _ -> error("revoked attach") }, { error("unexpected notice") })
        flow.begin(ScaleRole.Cup, "AA:01", "BOOKOO_SC") { probe }
        probe.weight.value = 12f
        flow.confirm(flow.state.value!!)
        runCurrent()
        flow.cancel()
        assertNull(flow.state.value)
        probe.released.complete(true)
        runCurrent()
        assertFalse(flow.pending)
    }

    @Test fun `release failure or changed ownership refuses attachment`() = runTest {
        for (releaseSucceeds in listOf(false, true)) {
            val probe = IdentificationProbeFixture()
            var available = true
            var notices = 0
            val flow = ScaleIdentificationFlow(this, { _, _ -> available }, { _, _ -> error("not available") }, { notices++ })
            flow.begin(ScaleRole.Dose, "AA:01", "BOOKOO_SC") { probe }
            probe.weight.value = 5f
            flow.confirm(flow.state.value!!)
            runCurrent()
            if (releaseSucceeds) available = false
            probe.released.complete(releaseSucceeds)
            runCurrent()
            assertEquals(1, notices)
            assertFalse(flow.pending)
        }
    }

    @Test fun `same physical address in a later session ignores stale confirm and cancel`() = runTest {
        val flow = ScaleIdentificationFlow(this, { _, _ -> true }, { _, _ -> error("not confirmed") }, { error("unavailable") })
        val first = IdentificationProbeFixture()
        flow.begin(ScaleRole.Dose, "AA:01", "BOOKOO_SC") { first }
        val stale = flow.state.value!!
        flow.cancel(stale)
        first.released.complete(true)
        runCurrent()
        val second = IdentificationProbeFixture()
        flow.begin(ScaleRole.Dose, "AA:01", "BOOKOO_SC") { second }
        val current = flow.state.value!!
        second.weight.value = 5f
        flow.confirm(stale)
        flow.cancel(stale)
        assertEquals(current, flow.state.value)
        flow.cancelRole(ScaleRole.Dose)
        second.released.complete(true)
        runCurrent()
        assertFalse(flow.pending)
    }
}
