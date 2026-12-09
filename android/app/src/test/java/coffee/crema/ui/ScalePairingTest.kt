package coffee.crema.ui

import coffee.crema.ble.BleTransport
import coffee.crema.core.ScaleRole
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue

@OptIn(ExperimentalCoroutinesApi::class)
class ScalePairingTest {
    private class Handle(override val address: String, override val name: String) : BleTransport.DeviceHandle

    private class Radio {
        val seen = MutableSharedFlow<BleTransport.ScanMatch>(extraBufferCapacity = 32)
        val transport = java.lang.reflect.Proxy.newProxyInstance(
            BleTransport::class.java.classLoader,
            arrayOf(BleTransport::class.java),
        ) { _, method, args ->
            when (method.name) {
                "scan" -> {
                    @Suppress("UNCHECKED_CAST")
                    val matches = args[0] as (String) -> Boolean
                    seen.filter { matches(it.name) }
                }
                else -> throw UnsupportedOperationException(method.name)
            }
        } as BleTransport

        fun advertise(address: String, name: String = "BOOKOO_SC"): BleTransport.ScanMatch {
            val match = BleTransport.ScanMatch(Handle(address, name), name)
            assertTrue(seen.tryEmit(match))
            return match
        }
    }

    @Test
    fun `both roles wait for an explicit choice and deduplicate a name match by address`() = runTest {
        for (role in listOf(ScaleRole.Cup, ScaleRole.Dose)) {
            val radio = Radio()
            val choices = mutableListOf<Pair<ScaleRole, String>>()
            val picker = ScalePairing(this, radio.transport, { _, _ -> true }, { selectedRole, match ->
                choices += selectedRole to match.device.address
                true
            })
            picker.begin(role, listOf("Bookoo"))
            runCurrent()
            radio.advertise("AA:01")
            radio.advertise("BB:02")
            radio.advertise("aa:01")
            radio.advertise("CC:03", "Unknown")
            runCurrent()
            assertEquals(listOf("aa:01", "BB:02"), picker.state.value?.candidates?.map { it.address })
            assertTrue(choices.isEmpty(), "discovery must not connect the first advertisement")
            val session = picker.state.value!!.session
            picker.choose(session, "BB:02")
            picker.choose(session, "AA:01")
            assertNull(picker.state.value)
            runCurrent()
            assertEquals(listOf(role to "BB:02"), choices)
            assertEquals(0, radio.seen.subscriptionCount.value)
        }
    }

    @Test
    fun `repeated Pair and cancellation do not replace the role or connect stale candidates`() = runTest {
        val radio = Radio()
        var connected = false
        val picker = ScalePairing(this, radio.transport, { _, _ -> true }, { _, _ -> connected = true; true })
        picker.begin(ScaleRole.Cup, listOf("BOOKOO"))
        runCurrent()
        radio.advertise("AA:01")
        runCurrent()
        picker.begin(ScaleRole.Dose, listOf("BOOKOO"))
        assertEquals(ScaleRole.Cup, picker.state.value?.role)
        val oldSession = picker.state.value!!.session
        picker.cancel()
        picker.begin(ScaleRole.Dose, listOf("BOOKOO"))
        runCurrent()
        assertTrue(picker.state.value?.candidates?.isEmpty() == true)
        radio.advertise("AA:01")
        runCurrent()
        picker.choose(oldSession, "AA:01")
        assertFalse(connected, "a stale tap must not select the same address for the new role")
        assertEquals(1, radio.seen.subscriptionCount.value)
        picker.cancel()
        runCurrent()
        assertEquals(0, radio.seen.subscriptionCount.value)
    }

    @Test
    fun `assigned address stays visible disabled and selection rechecks ownership after discovery`() = runTest {
        val radio = Radio()
        var other = "AA:01"
        var connected = false
        val picker = ScalePairing(this, radio.transport, { _, address -> !address.equals(other, ignoreCase = true) }, { _, _ -> connected = true; true })
        picker.begin(ScaleRole.Dose, listOf("BOOKOO"))
        runCurrent()
        radio.advertise("aa:01")
        radio.advertise("BB:02")
        runCurrent()
        assertEquals(listOf("aa:01", "BB:02"), picker.state.value?.candidates?.map { it.address })
        assertEquals(listOf(false, true), picker.state.value?.candidates?.map { it.available })
        other = "bb:02"
        picker.choose(picker.state.value!!.session, "BB:02")
        assertFalse(connected)
        assertEquals(listOf(true, false), picker.state.value?.candidates?.map { it.available })
        picker.cancel()
    }

    @Test
    fun `selection itself confirms exact role and handle after delayed release`() = runTest {
        val radio = Radio()
        val release = CompletableDeferred<Boolean>()
        val attached = mutableListOf<Pair<ScaleRole, BleTransport.ScanMatch>>()
        val picker = ScalePairing(this, radio.transport, { _, _ -> true }, { role, match -> attached += role to match; true },
            prepare = { release.await() }, notifyUnavailable = { error("unexpected refusal") })
        picker.begin(ScaleRole.Cup, listOf("BOOKOO"))
        runCurrent()
        radio.advertise("AA:01")
        val selected = radio.advertise("BB:02")
        runCurrent()
        val session = picker.state.value!!.session
        picker.choose(session, "BB:02")
        assertNull(picker.state.value, "no second identification prompt")
        assertTrue(picker.pending)
        runCurrent()
        picker.choose(session, "AA:01")
        picker.begin(ScaleRole.Dose, listOf("BOOKOO"))
        assertNull(picker.state.value)
        assertTrue(attached.isEmpty())
        release.complete(true)
        runCurrent()
        assertEquals(ScaleRole.Cup, attached.single().first)
        assertSame(selected, attached.single().second)
        assertFalse(picker.pending)
    }

    @Test
    fun `release failure or changed ownership prevents replacement`() = runTest {
        for (releaseSucceeds in listOf(false, true)) {
            val radio = Radio()
            val release = CompletableDeferred<Boolean>()
            var available = true
            var notices = 0
            var attaches = 0
            val picker = ScalePairing(this, radio.transport, { _, _ -> available }, { _, _ -> attaches++; true },
                prepare = { release.await() }, notifyUnavailable = { notices++ })
            picker.begin(ScaleRole.Dose, listOf("BOOKOO"))
            runCurrent()
            radio.advertise("BB:02")
            runCurrent()
            picker.choose(picker.state.value!!.session, "BB:02")
            runCurrent()
            if (releaseSucceeds) available = false
            release.complete(releaseSucceeds)
            runCurrent()
            assertEquals(1, notices)
            assertEquals(0, attaches)
            assertFalse(picker.pending)
        }
    }

    @Test
    fun `machine busy cancellation revokes an attachment waiting for release`() = runTest {
        val radio = Radio()
        val release = CompletableDeferred<Boolean>()
        var attaches = 0
        val picker = ScalePairing(this, radio.transport, { _, _ -> true }, { _, _ -> attaches++; true },
            prepare = { release.await() })
        picker.begin(ScaleRole.Dose, listOf("BOOKOO"))
        runCurrent()
        radio.advertise("BB:02")
        runCurrent()
        picker.choose(picker.state.value!!.session, "BB:02")
        runCurrent()
        assertTrue(picker.pending)
        picker.cancel()
        release.complete(true)
        runCurrent()
        assertEquals(0, attaches)
        assertFalse(picker.pending)
        assertNull(picker.state.value)
    }

    @Test
    fun `a busy destination refusal shows an error without another selection`() = runTest {
        val radio = Radio()
        var notices = 0
        val picker = ScalePairing(this, radio.transport, { _, _ -> true }, { _, _ -> false }, notifyUnavailable = { notices++ })
        picker.begin(ScaleRole.Cup, listOf("BOOKOO"))
        runCurrent()
        radio.advertise("AA:01")
        runCurrent()
        picker.choose(picker.state.value!!.session, "AA:01")
        runCurrent()
        assertEquals(1, notices)
        assertNull(picker.state.value)
        assertFalse(picker.pending)
    }

    @Test
    fun `discovery times out without choosing and releases the scan subscriber`() = runTest {
        val radio = Radio()
        var attaches = 0
        val picker = ScalePairing(this, radio.transport, { _, _ -> true }, { _, _ -> attaches++; true }, timeoutMs = 100)
        picker.begin(ScaleRole.Cup, listOf("BOOKOO"))
        runCurrent()
        advanceTimeBy(101)
        runCurrent()
        assertFalse(picker.state.value!!.scanning)
        assertEquals(0, attaches)
        assertEquals(0, radio.seen.subscriptionCount.value)
        picker.cancel()
    }
}
