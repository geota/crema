package coffee.crema.ble.proxy

import java.io.File
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket

/**
 * A port for a hub under test, which a remote can dial at 127.0.0.1.
 *
 * The relay listens on every interface. Asked for any free port there, macOS
 * also hands out one that another program holds on 127.0.0.1 alone, and a
 * loopback dial then reaches that program: the remote times out waiting for
 * the hub, or meets a server that speaks no WebSocket (#1015). So take the
 * port on 127.0.0.1 ([candidate]), then check that nothing holds it on any
 * interface. Without SO_REUSEADDR that bind fails if anyone does.
 */
internal fun freeHubPort(candidate: () -> Int = ::freeLoopbackPort): Int {
    repeat(50) {
        val port = candidate()
        val free = runCatching {
            ServerSocket().use {
                it.reuseAddress = false
                it.bind(InetSocketAddress(port))
            }
        }.isSuccess
        if (free) return port
    }
    error("no free port for a test hub in 50 tries")
}

private fun freeLoopbackPort(): Int = Socket().use {
    it.bind(InetSocketAddress(InetAddress.getLoopbackAddress(), 0))
    it.localPort
}

/** Give the app's own hub a [freeHubPort]: its relay binds the port it last
 *  had, saved under [filesDir]. Call it before Hub mode starts. */
internal fun saveFreeHubPort(filesDir: File): Int = freeHubPort().also { File(filesDir, "relayPort").writeText("$it") }

/** Start this relay, which must get the [freeHubPort] it asked for: on a
 *  fallback port another program could answer in its place. */
internal suspend fun LanRelayServer.startOnOwnPort(wanted: Int): Int {
    val bound = start()
    if (bound != wanted) {
        stop()
        error("the test hub's port $wanted was taken as it started")
    }
    return bound
}
