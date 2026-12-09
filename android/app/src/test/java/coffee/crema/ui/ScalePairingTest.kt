package coffee.crema.ui

import coffee.crema.ble.BleTransport
import coffee.crema.core.ScaleRole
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

        fun advertise(address: String, name: String = "BOOKOO_SC") {
            assertTrue(seen.tryEmit(BleTransport.ScanMatch(Handle(address, name), name)))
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
            assertEquals(listOf(role to "BB:02"), choices)
            assertNull(picker.state.value)
            runCurrent()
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
    fun `a busy destination refusing the choice keeps the picker open`() = runTest {
        val radio = Radio()
        var attempts = 0
        val picker = ScalePairing(this, radio.transport, { _, _ -> true }, { _, _ -> attempts++; false })
        picker.begin(ScaleRole.Cup, listOf("BOOKOO"))
        runCurrent()
        radio.advertise("AA:01")
        runCurrent()
        picker.choose(picker.state.value!!.session, "AA:01")
        assertEquals(1, attempts)
        assertEquals("That scale is no longer available.", picker.state.value?.message)
        picker.cancel()
    }

    @Test
    fun `discovery times out without choosing and releases the scan subscriber`() = runTest {
        val radio = Radio()
        val picker = ScalePairing(this, radio.transport, { _, _ -> true }, { _, _ -> error("not selected") }, timeoutMs = 100)
        picker.begin(ScaleRole.Cup, listOf("BOOKOO"))
        runCurrent()
        advanceTimeBy(101)
        runCurrent()
        assertFalse(picker.state.value!!.scanning)
        assertEquals(0, radio.seen.subscriptionCount.value)
        picker.cancel()
    }
}
