package coffee.crema.ui

import android.content.Context
import android.os.SystemClock
import coffee.crema.ble.BleSessionRecorder
import coffee.crema.ble.BleTransport
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.Command
import coffee.crema.core.CoreOutput
import coffee.crema.core.CremaBridge
import coffee.crema.core.Event
import coffee.crema.core.ScaleCapabilities
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json

/** A temporary scale-only core: the physical identification reading cannot
 * reach the real cup/dose slot, dose following, shot stops, relay or recorder.
 * The existing role continues running until an explicit confirmation. */
internal class ScaleIdentificationPreview(
    private val scope: CoroutineScope,
    transport: BleTransport,
    context: Context,
    private val json: Json,
    override val match: BleTransport.ScanMatch,
) : ScaleIdentificationProbe {
    private val bridge = CremaBridge().apply { setReadOnly(true) }
    override val weight = MutableStateFlow<Float?>(null)
    private val manager = ScaleBleManager(
        transport = transport,
        bridge = bridge,
        recorder = BleSessionRecorder(context).apply { enabled = false },
        onCoreOutput = { raw ->
            runCatching { json.decodeFromString(CoreOutput.serializer(), raw) }.getOrNull()
                ?.events?.filterIsInstance<Event.ScaleReading>()?.lastOrNull()?.content?.weight
                ?.takeIf { it.isFinite() }?.let { weight.value = it }
        },
        onStatus = {},
    )
    override val state = manager.state

    // The normal post-subscribe setup and keep-alive, never a tare, timer,
    // button action or any output from a notification. The preview core is
    // read-only and has no machine, saved configuration or role assignment.
    private suspend fun setupWrites(raw: String) {
        val output = json.decodeFromString(CoreOutput.serializer(), raw)
        for (command in output.commands.filterIsInstance<Command.WriteScale>()) {
            if (!manager.writeCommand(command.content.data.map { it.toByte() }.toByteArray())) break
        }
    }

    private val clockJob: Job = scope.launch {
        var configured = false
        var lastHeartbeat = 0L
        while (true) {
            delay(250)
            if (manager.state.value != ScaleBleManager.State.READY) {
                configured = false
                weight.value = null
                continue
            }
            if (!configured) {
                configured = true
                setupWrites(bridge.queryScaleSettings())
            }
            val now = SystemClock.elapsedRealtime()
            val interval = runCatching { bridge.scaleCapabilities()?.let { json.decodeFromString(ScaleCapabilities.serializer(), it).heartbeat_interval_ms?.toLong() } }.getOrNull()
            if (interval != null && now - lastHeartbeat >= interval) {
                lastHeartbeat = now
                val heartbeat = runCatching { bridge.scaleHeartbeat() }.getOrNull()
                if (heartbeat != null) setupWrites(heartbeat)
            }
        }
    }

    init { manager.connect(match.device, match.name) }

    private var closed = false

    /** Release before the real role opens this exact physical device. A timeout
     * means cancel, not race a second GATT connection against the first. */
    override suspend fun release(): Boolean {
        if (closed) return false
        closed = true
        clockJob.cancel()
        manager.disconnect()
        return try {
            manager.awaitRelease()
        } finally {
            manager.close()
            bridge.close()
        }
    }

    /** VM teardown: the transport's own close immediately follows. */
    override fun close() {
        if (closed) return
        closed = true
        clockJob.cancel()
        manager.disconnect()
        manager.close()
        bridge.close()
    }
}
