package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.headless.LegStart
import coffee.crema.headless.WindowView
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * The keep-alive service's bookkeeping (cohort review 2026-10-25, Android
 * P2-2). Ending a firmware flash used to RESTART the running service just to
 * change its notification text; a refused background restart then cleared
 * `running` while the old instance kept its wake lock, and no gate change
 * could stop it any more.
 */
class BackgroundConnectionControllerTest {

    private class FakeService : KeepAliveService {
        override var wanted = false
        override var inForeground = false
        var refuseStarts = false

        /** The start returns before onStartCommand runs. */
        var deferForeground = false
        override var onForeground: ((Boolean) -> Unit)? = null
        val starts = mutableListOf<Boolean>()
        val notificationUpdates = mutableListOf<Boolean>()
        val modes = mutableListOf<ServiceMode>()
        var stops = 0

        override fun start(mode: ServiceMode): Boolean {
            starts += mode.firmware
            modes += mode
            if (refuseStarts) return false
            if (!deferForeground) inForeground = true // the service's onStartCommand
            return true
        }

        override fun stop() {
            stops++
            inForeground = false
        }

        override fun update(mode: ServiceMode) {
            notificationUpdates += mode.firmware
            modes += mode
        }
    }

    // A stub context: with unitTests.isReturnDefaultValues every framework
    // call returns null/0, so "plugged in" starts false and receivers no-op.
    private class StubContext : ContextWrapper(null) {
        override fun getApplicationContext() = this
        override fun getPackageName() = "coffee.crema.test"
    }

    private fun controller(service: FakeService) =
        BackgroundConnectionController(StubContext(), service).apply { start() }

    @Test
    fun flashEndSwapsTheNotificationInPlaceInsteadOfRestarting() {
        val svc = FakeService()
        val c = controller(svc)
        c.setEnabled(true)
        c.setDe1Active(true)
        c.onPowerChanged(true)
        assertEquals(listOf(false), svc.starts)

        c.setFirmwareFlashActive(true)
        c.setForeground(false) // the flash runs 15–25 min; the user wanders off
        c.setFirmwareFlashActive(false)

        assertEquals(listOf(false), svc.starts, "no second startForegroundService")
        assertEquals(listOf(true, false), svc.notificationUpdates)
        // Still tracked: unplugging stops it (and its wake lock).
        c.onPowerChanged(false)
        assertEquals(1, svc.stops)
        assertTrue(!svc.wanted)
    }

    @Test
    fun aRefusedStartWhileAnInstanceIsForegroundKeepsTrackingIt() {
        val svc = FakeService()
        val c = controller(svc)
        c.setEnabled(true)
        c.setDe1Active(true)
        // An earlier instance is still foreground (a stop that waited for its
        // startForeground), and the platform refuses this start.
        svc.inForeground = true
        svc.refuseStarts = true
        c.onPowerChanged(true)
        assertEquals(1, svc.starts.size)
        assertTrue(svc.wanted)

        c.onPowerChanged(false)
        assertEquals(1, svc.stops, "the running instance is still stoppable")
    }

    @Test
    fun aRefusedStartWithNothingRunningIsForgotten() {
        val svc = FakeService()
        svc.refuseStarts = true
        val c = controller(svc)
        c.setEnabled(true)
        c.setDe1Active(true)
        c.onPowerChanged(true)
        assertTrue(!svc.wanted)
        // Next foreground entry retries.
        svc.refuseStarts = false
        c.setForeground(false)
        c.setForeground(true)
        assertEquals(2, svc.starts.size)
    }

    // ── The headless window's leg (#821) ──────────────────────────────────

    private val view = WindowView(windowId = 7, title = "Waking your DE1", text = "Connecting…", actions = false)

    @Test
    fun aWindowStartsTheServiceFromTheBackgroundOnceWithItsExemption() {
        val svc = FakeService()
        val c = controller(svc)
        c.setForeground(false)
        assertEquals(LegStart.Running, c.startHeadlessLeg())
        assertEquals(1, svc.starts.size, "started inside the exempt call")
        c.stopHeadlessLeg()
        assertEquals(1, svc.stops)
        // The exemption was used up: the keep-alive's own legs still wait
        // for the foreground.
        c.setEnabled(true)
        c.setDe1Active(true)
        c.onPowerChanged(true)
        assertEquals(1, svc.starts.size)
    }

    @Test
    fun aWindowIgnoresTheSettingAndTheChargingGate() {
        val svc = FakeService()
        val c = controller(svc)
        c.setForeground(false)
        c.startHeadlessLeg()
        c.setEnabled(false)
        c.onPowerChanged(false)
        assertEquals(0, svc.stops)
        assertTrue(svc.wanted)
    }

    @Test
    fun aStartStillInFlightIsPendingAndARefusedOneSaysSo() {
        val pending = FakeService().apply { deferForeground = true }
        assertEquals(LegStart.Pending, controller(pending).startHeadlessLeg())
        val refused = FakeService().apply { refuseStarts = true }
        val c = controller(refused)
        c.setForeground(false)
        assertEquals(LegStart.Refused, c.startHeadlessLeg())
        assertTrue(!refused.wanted)
    }

    @Test
    fun theServiceTellsTheWindowWhenItIsInTheForeground() {
        val svc = FakeService().apply { deferForeground = true }
        val c = controller(svc)
        val answers = mutableListOf<Boolean>()
        c.onServiceForeground = { answers += it }
        c.startHeadlessLeg()
        svc.onForeground?.invoke(true)
        assertEquals(listOf(true), answers)
    }

    /**
     * #968 item 3: a window on a session it didn't build, with the charging
     * keep-alive still wanted. startForeground() is refused (no Nearby
     * devices, or the background start isn't allowed after all): no service
     * runs, so nothing is tracked as running, and the next chance starts it
     * again (here, Crema coming to the front). Before, `running` stayed true
     * and no gate change could restart it.
     */
    @Test
    fun aRefusedStartForegroundIsForgottenAndTheNextChanceRetries() {
        val svc = FakeService().apply { deferForeground = true }
        val c = controller(svc)
        c.setEnabled(true)
        c.setDe1Active(true)
        c.onPowerChanged(true)
        // The charging leg's start is still in flight when Crema goes to the
        // background and a window joins it; startForeground() is refused.
        c.setForeground(false)
        assertEquals(1, svc.starts.size)
        val answers = mutableListOf<Boolean>()
        c.onServiceForeground = { answers += it }
        assertEquals(LegStart.Pending, c.startHeadlessLeg())
        svc.onForeground?.invoke(false)
        assertEquals(listOf(false), answers, "the window hears it")
        assertTrue(!svc.wanted)
        c.stopHeadlessLeg() // the window ends
        c.setForeground(true)
        assertEquals(2, svc.starts.size, "the keep-alive starts again")
    }

    /**
     * #1027 review 8: the refusal's answer ends the window, which drops its
     * leg and reconciles, with the charging leg still wanted and background
     * starts allowed. Nothing starts inside that answer, so the refused
     * instance's stop can't end a new one; the next gate change starts it.
     */
    @Test
    fun nothingStartsInsideARefusedStartsAnswer() {
        val svc = FakeService().apply { deferForeground = true }
        val c = controller(svc)
        c.setBackgroundStartAllowed(true)
        c.setEnabled(true)
        c.setDe1Active(true)
        c.onPowerChanged(true)
        c.setForeground(false)
        assertEquals(1, svc.starts.size)
        c.onServiceForeground = { ok -> if (!ok) c.stopHeadlessLeg() } // the window ends at once
        assertEquals(LegStart.Pending, c.startHeadlessLeg())
        svc.onForeground?.invoke(false)
        assertEquals(1, svc.starts.size, "no start inside the answer")
        assertTrue(!svc.wanted)
        c.onCompanionPresence()
        assertEquals(2, svc.starts.size, "the next chance starts it")
    }

    /** The same for the charging keep-alive's own start, with no window. */
    @Test
    fun aRefusedKeepAliveStartIsForgottenToo() {
        val svc = FakeService().apply { deferForeground = true }
        val c = controller(svc)
        c.setEnabled(true)
        c.setDe1Active(true)
        c.onPowerChanged(true)
        assertEquals(1, svc.starts.size)
        svc.onForeground?.invoke(false)
        c.setForeground(false)
        c.setForeground(true)
        assertEquals(2, svc.starts.size, "restarted on the next return to the foreground")
    }

    @Test
    fun theWakeLockIsUntimedOnlyForAFirmwareFlash() {
        val svc = FakeService()
        val c = controller(svc)
        c.startHeadlessLeg()
        c.showWindow(view, lockUntil = 5_000L)
        assertEquals(ServiceMode(window = view, wakeLock = WakeHold.Until(5_000L)), svc.modes.last())
        // The keep-alive's own leg comes on with no lock of its own: the window's stands.
        c.setEnabled(true)
        c.setDe1Active(true)
        c.onPowerChanged(true)
        assertEquals(WakeHold.Until(5_000L), svc.modes.last().wakeLock)
        // Its lock runs later: the later end.
        c.setKeepAliveLockUntil(9_000L)
        assertEquals(WakeHold.Until(9_000L), svc.modes.last().wakeLock)
        c.onPowerChanged(false)
        assertEquals(WakeHold.Until(5_000L), svc.modes.last().wakeLock, "off the charger, only the window's")
        // A firmware flash: untimed, and its text first.
        c.setFirmwareFlashActive(true)
        assertEquals(ServiceMode(firmware = true, window = view, wakeLock = WakeHold.Untimed), svc.modes.last())
    }

    /** B1-wakelock (#822): the charging keep-alive never holds an untimed lock. */
    @Test
    fun theChargingKeepAlivesLockIsTimedOrNone() {
        val svc = FakeService()
        val c = controller(svc)
        c.setEnabled(true)
        c.setDe1Active(true)
        c.onPowerChanged(true)
        assertEquals(1, svc.starts.size)
        assertEquals(WakeHold.None, svc.modes.last().wakeLock, "none until it's told an end")
        c.setKeepAliveLockUntil(7_000L)
        assertEquals(WakeHold.Until(7_000L), svc.modes.last().wakeLock)
        val updates = svc.modes.size
        c.setKeepAliveLockUntil(7_000L)
        assertEquals(updates, svc.modes.size, "the same end isn't sent again")
        c.setKeepAliveLockUntil(null)
        assertEquals(WakeHold.None, svc.modes.last().wakeLock, "the DE1 slept: released, the service runs on")
        assertEquals(0, svc.stops)
    }

    @Test
    fun theWindowsTextChangesInPlace() {
        val svc = FakeService()
        val c = controller(svc)
        c.startHeadlessLeg()
        c.showWindow(view, lockUntil = 5_000L)
        c.showWindow(view.copy(title = "Ready"), lockUntil = 5_000L)
        assertEquals(1, svc.starts.size, "never a restart")
        assertEquals("Ready", svc.modes.last().window?.title)
    }

    @Test
    fun theWindowsLegOffKeepsAnotherLegRunning() {
        val svc = FakeService()
        val c = controller(svc)
        c.setEnabled(true)
        c.setDe1Active(true)
        c.onPowerChanged(true)
        c.startHeadlessLeg()
        c.showWindow(view, lockUntil = 5_000L)
        c.stopHeadlessLeg()
        assertEquals(0, svc.stops)
        assertEquals(ServiceMode(), svc.modes.last(), "back to the keep-alive, which was told no lock")
    }
}
