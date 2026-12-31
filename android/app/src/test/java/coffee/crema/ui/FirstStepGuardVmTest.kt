package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.BleSessionRecorder
import coffee.crema.ble.proxy.ReplayBleTransport
import coffee.crema.core.NotificationSource
import coffee.crema.settings.ConfigSnapshot
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * The first-step guard (X102) where this device's core didn't upload the
 * profile a shot runs: a remote takes its hub's word for it, and a replay its
 * capture's.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class FirstStepGuardVmTest {
    private val store = ViewModelStore()
    private var fixture: RemoteFixture? = null

    @After fun tearDown() {
        VmHarness.end(store)
        fixture?.kill()
    }

    private fun sampleIn(frame: Int): ByteArray = intArrayOf(
        0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00,
        0x60, 0x40, frame, 0x96,
    ).map { it.toByte() }.toByteArray()

    /** The step a shot on the DE1's frame 2 shows. */
    private fun stepOnFrame2(vm: MainViewModel, at: ULong): String {
        val bridge = VmHarness.bridge(vm)
        bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), at)
        return bridge.onNotification(NotificationSource.DE1_SHOT_SAMPLE, sampleIn(2), at + 100uL)
    }

    @Test
    fun `a remote numbers the steps by its hub's guard`() {
        val f = RemoteFixture(store).also { fixture = it }
        val vm = f.start()
        f.push(RemoteFixture.S.copy(firstStepGuard = true))
        VmHarness.idleUntil("the hub's guard") { VmHarness.bridge(vm).firstStepGuard() }
        val out = stepOnFrame2(vm, 1_000uL)
        assertTrue("\"ShotFrameChanged\",\"content\":{\"frame\":1}" in out, out)
        // A hub that says nothing about it (an older one) has none.
        f.push(RemoteFixture.S)
        VmHarness.idleUntil("no guard") { !VmHarness.bridge(vm).firstStepGuard() }
    }

    @Test
    fun `a hub's snapshot says its core's guard`() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        fun said() = coreJson.decodeFromString(ConfigSnapshot.serializer(), VmHarness.remoteConfig(vm).configSnapshotJson()).firstStepGuard
        assertEquals(false, said())
        VmHarness.bridge(vm).setFirstStepGuard(true)
        assertEquals(true, said())
    }

    /** What a session file says of its shots, and what replaying it tells the core. */
    @Test
    fun `a session capture carries each change of the guard to its replay`() {
        val app = VmHarness.app()
        val rec = BleSessionRecorder(app).apply { sessionsKeepOf = { BleSessionRecorder.SESSIONS_ALL } }
        val path = rec.open()!!
        val state = byteArrayOf(4, 5)
        for ((i, on) in listOf(false, true, true, false).withIndex()) {
            val t = 1_000L * i
            rec.recordInbound(NotificationSource.DE1_STATE, state, t)
            rec.recordFirstStepGuard(on, t + 1)
        }
        rec.close()
        val body = File(path).readText()
        File(path).delete()
        assertEquals(2, body.lineSequence().count { "META" in it }, "only the changes: $body")

        val lines = ReplayBleTransport.parse(body)
        assertEquals(listOf(true, false), lines.mapNotNull { it.firstStepGuard })
        val told = CopyOnWriteArrayList<Boolean>()
        runBlocking {
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
            try {
                val replay = ReplayBleTransport(lines, scope, "DE1", "DE1:REPLAY", { null }, onFirstStepGuard = { told += it })
                replay.connect(replay.scan { true }.first().device)
                withTimeout(5_000) { while (told.size < 3) delay(10) }
            } finally {
                scope.cancel()
            }
        }
        // None until the file says so.
        assertEquals(listOf(false, true, false), told.toList())
    }
}
