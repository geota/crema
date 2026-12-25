package coffee.crema.mqtt

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import coffee.crema.ble.proxy.NSD_RESOLVE_RETRY_MS
import coffee.crema.ble.proxy.NsdResolveOutcome
import coffee.crema.ble.proxy.awaitNsdResolve
import coffee.crema.ble.proxy.sanitizePeerName
import coffee.crema.ble.proxy.shouldRetryNsdResolve
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.channelFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.net.URI
import java.util.concurrent.ConcurrentHashMap

/*
 * Finding the broker (#827, spec "Finding the broker"): brokers that announce
 * `_mqtt._tcp`, and Home Assistants, whose Mosquitto add-on announces nothing,
 * so their two MQTT ports are tried. A try opens a TCP connection and closes
 * it: nothing is sent, so no sign-in and no TLS.
 */

/** A broker on this network, as the setup lists it. */
data class MqttFoundBroker(
    val name: String,
    /** The host to connect to: the name it gives itself when that leads to its address, else the address. */
    val host: String,
    /** The ports that answered, or the one it announces. */
    val ports: List<Int>,
    /** It announces `_mqtt._tcp`; else a Home Assistant whose ports were tried. */
    val announced: Boolean,
)

/** One service on the network, resolved. */
data class MqttService(val name: String, val address: InetAddress, val port: Int, val txt: Map<String, String> = emptyMap())

sealed interface MqttServiceEvent {
    data class Found(val id: String, val service: MqttService) : MqttServiceEvent
    data class Lost(val id: String) : MqttServiceEvent
}

class MqttFinder(
    /** The services of one type, while collected. */
    private val browse: (type: String) -> Flow<MqttServiceEvent>,
    /** Whether something listens on a port ([portAnswers]). */
    private val answers: suspend (address: InetAddress, port: Int) -> Boolean = ::portAnswers,
    /** The addresses a name leads to; none when it doesn't. */
    private val lookup: suspend (host: String) -> List<InetAddress> = ::addressesOf,
) {
    constructor(context: Context) : this(browse = { nsdServices(context, it) })

    /** The brokers found so far, while collected: the search stops with the collector. */
    fun search(): Flow<List<MqttFoundBroker>> = channelFlow {
        val found = ConcurrentHashMap<String, MqttFoundBroker>()
        val wanted = ConcurrentHashMap.newKeySet<String>()
        suspend fun publish() = send(found.values.sortedWith(compareBy({ it.announced }, { it.name }, { it.host })))
        for (type in listOf(HOME_ASSISTANT, MQTT)) launch {
            browse(type).collect { event ->
                when (event) {
                    is MqttServiceEvent.Lost -> {
                        wanted -= type + event.id
                        if (found.remove(type + event.id) != null) publish()
                    }
                    is MqttServiceEvent.Found -> {
                        val key = type + event.id
                        wanted += key
                        launch {
                            val broker = if (type == MQTT) announced(event.service) else homeAssistant(event.service)
                            // It may have left while its ports were tried.
                            if (key !in wanted) return@launch
                            val was = if (broker == null) found.remove(key) else found.put(key, broker)
                            if (was != broker) publish()
                        }
                    }
                }
            }
        }
    }

    private fun announced(s: MqttService): MqttFoundBroker? = s.port.takeIf { it in 1..65535 }?.let {
        MqttFoundBroker(sanitizePeerName(s.name), s.address.hostAddress.orEmpty(), listOf(it), announced = true)
    }

    private suspend fun homeAssistant(s: MqttService): MqttFoundBroker? = coroutineScope {
        val ports = PORTS.map { p -> async { p.takeIf { answers(s.address, p) } } }.awaitAll().filterNotNull()
        if (ports.isEmpty()) return@coroutineScope null
        // Its own name outlives a new address from the router, but only if it leads there now.
        val named = HA_URLS.firstNotNullOfOrNull { key -> s.txt[key]?.let(::hostOf) }?.takeIf { s.address in lookup(it) }
        MqttFoundBroker(sanitizePeerName(s.name), named ?: s.address.hostAddress.orEmpty(), ports, announced = false)
    }

    companion object {
        const val MQTT = "_mqtt._tcp."
        const val HOME_ASSISTANT = "_home-assistant._tcp."
        val PORTS = listOf(MqttShellSettings.DEFAULT_PORT, MqttShellSettings.DEFAULT_TLS_PORT)

        /** Home Assistant's own addresses in its announcement. */
        private val HA_URLS = listOf("internal_url", "base_url")

        private fun hostOf(url: String): String? = runCatching { URI(url).host }.getOrNull()?.takeIf { mqttHostProblem(it) == null }
    }
}

/** How long a port may take to answer. */
private const val PORT_TIMEOUT_MS = 2_000

/** An open port keeps the connection this long without a word; a forwarder with nothing behind it hangs up. */
private const val PORT_HOLD_MS = 300

/** Whether something listens on [address]:[port]: connect, wait a moment, close. Nothing is sent. */
internal suspend fun portAnswers(address: InetAddress, port: Int): Boolean = withContext(Dispatchers.IO) {
    runCatching {
        Socket().use { socket ->
            socket.connect(InetSocketAddress(address, port), PORT_TIMEOUT_MS)
            socket.soTimeout = PORT_HOLD_MS
            try {
                socket.getInputStream().read() >= 0
            } catch (e: SocketTimeoutException) {
                true
            }
        }
    }.getOrDefault(false)
}

private suspend fun addressesOf(host: String): List<InetAddress> = withContext(Dispatchers.IO) {
    runCatching { InetAddress.getAllByName(host).toList() }.getOrDefault(emptyList())
}

/** NSD resolves one service at a time. */
private val resolveLock = Mutex()

/** The services of [type] on this network ([NsdManager]), each resolved, while collected. */
private fun nsdServices(context: Context, type: String): Flow<MqttServiceEvent> = callbackFlow {
    val nsd = context.applicationContext.getSystemService(Context.NSD_SERVICE) as NsdManager
    val wanted = ConcurrentHashMap.newKeySet<String>()
    val listener = object : NsdManager.DiscoveryListener {
        override fun onDiscoveryStarted(t: String) {}
        override fun onDiscoveryStopped(t: String) {}
        override fun onStartDiscoveryFailed(t: String, code: Int) {}
        override fun onStopDiscoveryFailed(t: String, code: Int) {}
        override fun onServiceLost(info: NsdServiceInfo) {
            wanted -= info.serviceName
            trySend(MqttServiceEvent.Lost(info.serviceName))
        }

        override fun onServiceFound(info: NsdServiceInfo) {
            wanted += info.serviceName
            launch {
                var attempt = 1
                while (info.serviceName in wanted) {
                    val outcome = resolveLock.withLock { resolve(nsd, info) }
                    if (outcome is NsdResolveOutcome.Resolved) {
                        serviceOf(outcome.value)?.let { if (info.serviceName in wanted) send(MqttServiceEvent.Found(info.serviceName, it)) }
                        return@launch
                    }
                    if (!shouldRetryNsdResolve(outcome, attempt, Build.VERSION.SDK_INT)) return@launch
                    delay(NSD_RESOLVE_RETRY_MS * attempt++)
                }
            }
        }
    }
    runCatching { nsd.discoverServices(type, NsdManager.PROTOCOL_DNS_SD, listener) }
    awaitClose { runCatching { nsd.stopServiceDiscovery(listener) } }
}

@Suppress("DEPRECATION") // resolveService: the way that works from API 31, as PeerDiscovery's.
private suspend fun resolve(nsd: NsdManager, info: NsdServiceInfo): NsdResolveOutcome<NsdServiceInfo> {
    val result = CompletableDeferred<NsdResolveOutcome<NsdServiceInfo>>()
    val listener = object : NsdManager.ResolveListener {
        override fun onResolveFailed(s: NsdServiceInfo, code: Int) { result.complete(NsdResolveOutcome.Failed(code)) }
        override fun onServiceResolved(s: NsdServiceInfo) { result.complete(NsdResolveOutcome.Resolved(s)) }
    }
    return awaitNsdResolve(
        start = { nsd.resolveService(info, listener) },
        result = result,
        cancel = {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) runCatching { nsd.stopServiceResolution(listener) }
        },
    )
}

private fun serviceOf(info: NsdServiceInfo): MqttService? {
    val all = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        info.hostAddresses
    } else {
        @Suppress("DEPRECATION") listOfNotNull(info.host)
    }
    // IPv4 first: a link-local IPv6 address names this device's interface.
    val address = all.firstOrNull { it is Inet4Address } ?: all.firstOrNull() ?: return null
    return MqttService(info.serviceName, address, info.port, info.attributes.mapValues { (_, v) -> v?.let { String(it, Charsets.UTF_8) }.orEmpty() })
}
