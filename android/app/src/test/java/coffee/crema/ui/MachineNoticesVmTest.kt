package coffee.crema.ui

import android.Manifest
import android.app.Application
import android.app.NotificationManager
import androidx.lifecycle.ViewModelStore
import coffee.crema.MachineNotices
import coffee.crema.core.NotificationSource
import coffee.crema.maintenance.defaultMaintenanceState
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File
import kotlinx.coroutines.runBlocking
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The session posts Shot done for a shot it records while Crema isn't on
 * screen, and Descale due once per descale cycle (#825), through the real
 * view model and core.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class MachineNoticesVmTest {
    @Before
    fun setUp() {
        coffee.crema.persist.SafeFile.openAllForTest()
        shadowOf(VmHarness.app()).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
    }

    private var store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private val manager get() = VmHarness.app().getSystemService(NotificationManager::class.java)

    private fun vm(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        return vm
    }

    private fun sampleIn(frame: Int): ByteArray = intArrayOf(
        0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00,
        0x60, 0x40, frame, 0x96,
    ).map { it.toByte() }.toByteArray()

    private fun apply(vm: MainViewModel, raw: String) {
        VmHarness.deliverCoreOutput(vm, raw)
        VmHarness.idle()
    }

    /** A 12 s pour, then Idle: a shot, not an aborted pull. */
    private fun pour(vm: MainViewModel, at: Long = 1_000) {
        val bridge = VmHarness.bridge(vm)
        apply(vm, bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), at.toULong()))
        for (i in 1..48) {
            apply(vm, bridge.onNotification(NotificationSource.DE1_SHOT_SAMPLE, sampleIn(listOf(0, 2, 2, 3)[minOf(i - 1, 3)]), (at + 250 * i).toULong()))
        }
        apply(vm, bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), (at + 250 * 49).toULong()))
    }

    @Test
    fun `a shot recorded with Crema in the background posts Shot done for it`() {
        val vm = vm()
        vm.setAppForeground(false)
        pour(vm)
        // The capture runs on the core lane: wait for its notice, not just the row.
        VmHarness.idleUntil("Shot done", 5_000) { shadowOf(manager).getNotification(MachineNotices.SHOT_DONE_ID) != null }
        val n = shadowOf(manager).getNotification(MachineNotices.SHOT_DONE_ID)
        assertEquals("Shot done", n?.extras?.getString("android.title"))
        assertEquals(VmHarness.rows(vm).single().id, shadowOf(n!!.contentIntent).savedIntent.getStringExtra(MachineNotices.EXTRA_OPEN_SHOT))
        assertTrue(n.extras.getString("android.text")!!.contains(" s"), n.extras.getString("android.text"))
    }

    @Test
    fun `a shot recorded with Crema on screen posts nothing`() {
        val vm = vm()
        vm.setAppForeground(true)
        pour(vm)
        VmHarness.idleUntil("the shot to be recorded", 5_000) { VmHarness.rows(vm).isNotEmpty() }
        // Past the capture's tail on the core lane.
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertNull(shadowOf(manager).getNotification(MachineNotices.SHOT_DONE_ID))
    }

    @Test
    fun `a newer kept foreground shot clears the previous background notice`() {
        val vm = vm()
        vm.setAppForeground(false)
        pour(vm)
        VmHarness.idleUntil("Shot done", 5_000) { shadowOf(manager).getNotification(MachineNotices.SHOT_DONE_ID) != null }
        assertNotNull(shadowOf(manager).getNotification(MachineNotices.SHOT_DONE_ID))
        vm.setAppForeground(true)
        pour(vm, at = 20_000)
        VmHarness.idleUntil("both shots recorded", 5_000) { VmHarness.rows(vm).size == 2 }
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertNull(shadowOf(manager).getNotification(MachineNotices.SHOT_DONE_ID))
    }

    @Test
    fun `forgetting the remembered DE1 revokes its notice at the actual settings boundary`() {
        val app = VmHarness.app()
        runBlocking {
            val prefs = coffee.crema.settings.SettingsStore(app, coreJson)
            prefs.load()
            assertTrue(prefs.save(coffee.crema.settings.AppPrefs(de1Address = "02:00:00:00:00:01")))
        }
        val vm = vm()
        val machine = assertNotNull(vm.noticeMachine())
        MachineNotices.shotDone(app, coffee.crema.core.newShotId(), "Recorded shot", machine)
        assertNotNull(shadowOf(manager).getNotification(MachineNotices.SHOT_DONE_ID))
        vm.forgetDe1()
        vm.answerForget(true)
        assertNull(vm.noticeMachine())
        assertNull(shadowOf(manager).getNotification(MachineNotices.SHOT_DONE_ID))
    }

    private fun overdue(descaleAtMs: Long) {
        val state = defaultMaintenanceState(descaleAtMs).copy(totalLitres = 130.0, descaleBaselineLitres = 0.0, descaleAtMs = descaleAtMs)
        File(VmHarness.app().filesDir, "maintenance.json").writeText(coreJson.encodeToString(coffee.crema.core.MaintenanceState.serializer(), state))
    }

    @Test
    fun `descale due posts once per cycle, across a relaunch`() {
        overdue(descaleAtMs = 1_000L)
        vm()
        val n = shadowOf(manager).getNotification(MachineNotices.DESCALE_DUE_ID)
        assertEquals("Descale due · 130 L since the last descale", n?.extras?.getString("android.text"))
        manager.cancelAll()

        // A relaunch, still due: not again.
        VmHarness.end(store)
        store = ViewModelStore()
        val again = vm()
        assertNull(shadowOf(manager).getNotification(MachineNotices.DESCALE_DUE_ID), "once per cycle")

        // A descale starts a new cycle: due again later, it posts again.
        again.markDescaled()
        VmHarness.drainCoreLane(again)
        VmHarness.idle()
        assertNull(shadowOf(manager).getNotification(MachineNotices.DESCALE_DUE_ID), "just descaled: not due")
        VmHarness.end(store)
        store = ViewModelStore()
        overdue(descaleAtMs = 2_000L)
        vm()
        assertTrue(shadowOf(manager).getNotification(MachineNotices.DESCALE_DUE_ID) != null, "the next cycle's notice")
    }

    @Test
    fun `a cycle found due with the notice off doesn't post when it's turned on`() {
        coffee.crema.NotificationSwitches.setDescaleDue(VmHarness.app(), false)
        overdue(descaleAtMs = 1_000L)
        vm()
        coffee.crema.NotificationSwitches.setDescaleDue(VmHarness.app(), true)
        VmHarness.end(store)
        store = ViewModelStore()
        vm()
        assertNull(shadowOf(manager).getNotification(MachineNotices.DESCALE_DUE_ID))
    }
}
