package coffee.crema.ble.proxy

import java.net.InetAddress
import java.net.ServerSocket
import kotlin.test.Test
import kotlin.test.assertEquals

/** A test hub's port is its own (#1015): see [freeHubPort]. */
class HubPortTest {

    @Test
    fun `a port another program holds is passed over, on loopback alone or everywhere`() {
        val own = freeHubPort()
        ServerSocket(0, 50, InetAddress.getLoopbackAddress()).use { onLoopback ->
            ServerSocket(0).use { everywhere ->
                val offered = ArrayDeque(listOf(onLoopback.localPort, everywhere.localPort, own))
                assertEquals(own, freeHubPort { offered.removeFirst() })
            }
        }
    }
}
