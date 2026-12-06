package coffee.crema.ble

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOf
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * One scale, one role (#665): each role's scan passes over the other role's
 * remembered scale, so connecting "any scale" never takes the dose scale as
 * the cup scale, nor the cup scale as the dose scale.
 */
class ScaleRoleScanTest {

    private class Handle(override val address: String, override val name: String?) : BleTransport.DeviceHandle

    /** A transport whose scan sees two Bookoos: the other role's first. */
    private fun twoScales(): BleTransport = java.lang.reflect.Proxy.newProxyInstance(
        BleTransport::class.java.classLoader,
        arrayOf(BleTransport::class.java),
    ) { _, method, _ ->
        when (method.name) {
            "scan" -> flowOf(
                BleTransport.ScanMatch(Handle("AA:AA", "BOOKOO_SC 1111"), "BOOKOO_SC 1111"),
                BleTransport.ScanMatch(Handle("BB:BB", "BOOKOO_SC 2222"), "BOOKOO_SC 2222"),
            )
            else -> throw UnsupportedOperationException(method.name)
        }
    } as BleTransport

    private fun found(skip: (String) -> Boolean): String {
        val scanner = BleScanner(twoScales(), {}, Dispatchers.Unconfined)
        val done = CountDownLatch(1)
        var address = ""
        scanner.scanFor("Scale", { it.startsWith("BOOKOO") }, skip = skip) { device, _ ->
            address = device.address
            done.countDown()
        }
        assertTrue(done.await(5, TimeUnit.SECONDS), "a scale was found")
        return address
    }

    @Test
    fun `anyScaleScanSkipsDoseAddress`() {
        // The dose scale is AA: the cup scale's scan takes BB.
        assertEquals("BB:BB", found { it == "AA:AA" })
    }

    @Test
    fun `doseScanSkipsCupAddress`() {
        // The cup scale is BB and comes second: the dose scan takes AA, the
        // first it sees that isn't the cup scale.
        assertEquals("AA:AA", found { it == "BB:BB" })
        // With no other role, the first match wins, as before.
        assertEquals("AA:AA", found { false })
    }
}
