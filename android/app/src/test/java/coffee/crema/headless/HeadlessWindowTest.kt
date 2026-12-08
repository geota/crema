package coffee.crema.headless

import coffee.crema.core.HeadlessOutcome
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The headless window's state machine (#821; session-holder deep dive §7.3
 * and §7.6 rows 13, 14, 17, 18, 21), on a fake clock and a fake session.
 */
class HeadlessWindowTest {

    private class FakePort : WindowPort {
        var clock = 1_000_000L
        var preflight: Preflight = Preflight.Ok
        var leg = LegStart.Running
        var wakeAnswer = HeadlessOutcome.SENT
        var sleepAnswer = HeadlessOutcome.SENT
        var due: Long? = null
        val wakes = mutableListOf<Boolean>()
        var sleeps = 0
        var keepAwakes = 0
        val notices = mutableListOf<WindowNotice>()
        val calls = mutableListOf<String>()
        val logs = mutableListOf<String>()
        val cancelled = mutableListOf<WindowActionBinding>()
        var view: WindowView? = null
        var wakeLockUntil: Long? = null
        var backstop: Pair<Int, Long>? = null
        var legOn = false

        override fun now() = clock
        override fun wallNow() = 1_700_000_000_000L + clock
        override fun timeLabel(wallMs: Long) = "T$wallMs"
        override fun preflight() = preflight
        override fun startLeg(): LegStart {
            calls += "startLeg"
            legOn = leg != LegStart.Refused
            return leg
        }
        override fun stopLeg() {
            calls += "stopLeg"
            legOn = false
        }
        override fun wake(unattended: Boolean): HeadlessOutcome {
            wakes += unattended
            return wakeAnswer
        }
        val sleepReceipts = mutableListOf<coffee.crema.ShotSleepReceipt?>()
        override fun sleep(receipt: coffee.crema.ShotSleepReceipt?): HeadlessOutcome {
            sleepReceipts += receipt
            sleeps++
            return sleepAnswer
        }
        override fun sleepDueMs() = due
        override fun keepAwake() {
            keepAwakes++
            due = clock + 30 * MIN
        }
        override fun show(view: WindowView?, wakeLockUntil: Long?) {
            this.view = view
            this.wakeLockUntil = wakeLockUntil
        }
        override fun armBackstop(binding: WindowActionBinding, atMs: Long) {
            backstop = binding.windowId to atMs
        }
        override fun cancelActions(binding: WindowActionBinding) {
            cancelled += binding
            calls += "cancelActions"
            backstop = null
        }
        override fun notice(notice: WindowNotice) {
            notices += notice
        }
        override fun endSession() {
            calls += "endSession"
            legOn = false
        }
        override fun log(line: String) { logs += line }
    }

    private val port = FakePort()
    private val window = HeadlessWindow(port)

    private fun receipt() = coffee.crema.ShotSleepReceipt(
        "test-token", "shot:01919999-0000-7000-8000-000000000001",
        coffee.crema.NoticeMachine("02:00:00:00:00:01", "normal"),
    )

    @Test fun notificationSleepForwardsItsReceiptWhenCremaIsOpen() {
        val binding = receipt()
        window.start(WindowReason.NotificationAction(binding), builtSession = false, appInFront = true)
        assertEquals(binding, port.sleepReceipts.single())
        assertFalse(window.live)
    }

    @Test fun notificationSleepRechecksPreflightWhenAssociationChangesWhileConnecting() {
        val binding = receipt()
        window.start(WindowReason.NotificationAction(binding), builtSession = true, appInFront = false)
        assertEquals(binding, window.notificationReceipt)
        port.preflight = Preflight.Fail("Machine association changed")
        window.onLink(true)
        assertTrue(port.sleepReceipts.isEmpty())
        assertFalse(window.live)
    }

    @Test fun notificationSleepForwardsItsReceiptAfterConnectionWait() {
        val binding = receipt()
        window.start(WindowReason.NotificationAction(binding), builtSession = true, appInFront = false)
        assertTrue(port.sleepReceipts.isEmpty())
        window.onLink(true)
        assertEquals(binding, port.sleepReceipts.single())
    }

    private fun startWake(reason: WindowReason = WindowReason.WidgetWake, built: Boolean = true) =
        window.start(reason, builtSession = built, appInFront = false)

    /** A wake window whose DE1 woke. */
    private fun awake() {
        startWake()
        window.onLink(true)
        window.onMachineState(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
    }

    @Test
    fun row13_a_wake_window_connects_wakes_once_and_ends_when_the_de1_sleeps() {
        startWake()
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
        assertEquals("Waking your DE1", port.view?.title)
        assertTrue(port.wakes.isEmpty(), "no write before the link is ready")
        window.onLink(true)
        assertEquals(listOf(true), port.wakes, "one unattended wake")
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        window.onMachineState(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        assertTrue(port.view!!.actions, "Sleep now, Keep awake, Open")
        window.onMachineState(asleep = true)
        assertNull(window.phase)
        assertEquals(listOf("startLeg", "cancelActions", "endSession"), port.calls)
        assertTrue(port.notices.isEmpty())
    }

    @Test
    fun the_wake_waits_for_the_core_to_be_ready() {
        port.wakeAnswer = HeadlessOutcome.NOT_READY
        startWake()
        window.onLink(true)
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
        port.wakeAnswer = HeadlessOutcome.SENT
        window.onMachineState(asleep = true) // the first report on the link
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        assertEquals(2, port.wakes.size)
    }

    @Test
    fun one_wake_per_window_whatever_the_link_does() {
        startWake()
        window.onLink(true)
        window.onLink(false)
        window.onLink(true)
        window.onMachineState(asleep = true)
        window.check()
        assertEquals(1, port.wakes.size, "the latch survives the reconnect")
        assertTrue(window.wakeSent)
    }

    @Test
    fun an_awake_de1_gets_no_wake_and_no_sleep_duty() {
        port.wakeAnswer = HeadlessOutcome.ALREADY_THERE
        startWake()
        window.onLink(true)
        assertNull(window.phase)
        assertEquals(0, port.sleeps)
        assertTrue(port.notices.isEmpty())
        assertEquals("endSession", port.calls.last())
    }

    @Test
    fun row14_an_unreachable_de1_gives_up_after_ten_minutes() {
        startWake()
        port.clock += HeadlessWindow.CONNECT_TIMEOUT_MS - 1
        window.check()
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
        port.clock += 1
        window.check()
        assertNull(window.phase)
        assertEquals(1, port.notices.size)
        assertTrue(port.notices.single() is WindowNotice.Unreachable)
        assertEquals("endSession", port.calls.last())
    }

    @Test
    fun row17_a_firmware_flash_refuses_the_wake_once() {
        port.wakeAnswer = HeadlessOutcome.FIRMWARE_UPDATE
        startWake()
        window.onLink(true)
        window.onLink(true)
        assertNull(window.phase)
        assertEquals(1, port.wakes.size, "no retry")
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
    }

    @Test
    fun row18_a_refused_foreground_start_ends_with_a_notice() {
        port.leg = LegStart.Refused
        startWake()
        assertNull(window.phase)
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
        assertEquals("endSession", port.calls.last())
    }

    @Test
    fun row18_startForeground_failing_ends_with_a_notice() {
        port.leg = LegStart.Pending
        startWake()
        window.onServiceForeground(false)
        assertNull(window.phase)
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
    }

    @Test
    fun nothing_connects_before_the_service_is_in_the_foreground() {
        port.leg = LegStart.Pending
        startWake()
        window.onLink(true)
        assertEquals(HeadlessWindow.Phase.Starting, window.phase)
        assertTrue(port.wakes.isEmpty())
        window.onServiceForeground(true)
        assertEquals(1, port.wakes.size)
    }

    @Test
    fun a_service_that_never_confirms_ends_the_window() {
        port.leg = LegStart.Pending
        startWake()
        port.clock += HeadlessWindow.FOREGROUND_TIMEOUT_MS
        window.check()
        assertNull(window.phase)
    }

    @Test
    fun a_failed_preflight_ends_before_the_service_starts() {
        port.preflight = Preflight.Fail("Bluetooth is off.")
        startWake()
        assertNull(window.phase)
        assertFalse("startLeg" in port.calls)
        assertEquals(WindowNotice.CouldNotWake("Bluetooth is off."), port.notices.single())
    }

    @Test
    fun a_preflight_still_loading_is_asked_again() {
        port.preflight = Preflight.Wait
        startWake()
        window.onLink(true)
        assertTrue(port.wakes.isEmpty())
        port.preflight = Preflight.Fail("No DE1 is paired.")
        window.check()
        assertNull(window.phase)
        assertEquals(WindowNotice.CouldNotWake("No DE1 is paired."), port.notices.single())
    }

    @Test
    fun a_wake_the_de1_never_answers_ends_after_a_minute() {
        startWake()
        window.onLink(true)
        port.clock += HeadlessWindow.WAKING_TIMEOUT_MS
        window.check()
        assertNull(window.phase)
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
    }

    @Test
    fun a_widget_sleep_sleeps_and_ends_on_the_report() {
        window.start(WindowReason.WidgetSleep, builtSession = true, appInFront = false)
        assertEquals("Putting your DE1 to sleep", port.view?.title)
        window.onLink(true)
        assertEquals(1, port.sleeps)
        assertTrue(port.wakes.isEmpty())
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        window.onMachineState(asleep = true)
        assertNull(window.phase)
    }

    @Test
    fun a_widget_sleep_on_a_busy_de1_says_so_and_ends() {
        port.sleepAnswer = HeadlessOutcome.BUSY
        window.start(WindowReason.WidgetSleep, builtSession = true, appInFront = false)
        window.onLink(true)
        assertNull(window.phase)
        assertEquals(WindowNotice.Busy, port.notices.single())
    }

    @Test
    fun a_widget_sleep_gives_up_on_the_link_after_two_minutes() {
        window.start(WindowReason.WidgetSleep, builtSession = true, appInFront = false)
        port.clock += HeadlessWindow.SLEEP_CONNECT_TIMEOUT_MS
        window.check()
        assertNull(window.phase)
        assertEquals(WindowNotice.Unreachable(port.wallNow() - HeadlessWindow.SLEEP_CONNECT_TIMEOUT_MS, true), port.notices.single())
    }

    @Test
    fun a_sleep_the_de1_never_confirms_ends_after_a_minute() {
        window.start(WindowReason.WidgetSleep, builtSession = true, appInFront = false)
        window.onLink(true)
        window.onMachineState(asleep = false)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        port.clock += HeadlessWindow.SLEEP_CONFIRM_MS - 1
        window.check()
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase, "not before the minute")
        port.clock += 1
        window.check()
        assertNull(window.phase, "the Sleeping deadline ends it")
        assertEquals(listOf("endSession"), port.calls.filter { it == "endSession" })
    }

    @Test
    fun a_widget_sleep_on_an_asleep_de1_ends_at_once() {
        port.sleepAnswer = HeadlessOutcome.ALREADY_THERE
        window.start(WindowReason.WidgetSleep, builtSession = true, appInFront = false)
        window.onLink(true)
        assertEquals(1, port.sleeps)
        assertNull(window.phase)
        assertTrue(port.notices.isEmpty())
    }

    @Test
    fun a_sleep_window_sends_one_sleep_whatever_the_link_does() {
        window.start(WindowReason.WidgetSleep, builtSession = true, appInFront = false)
        window.onLink(true)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        // The link drops and comes back before the DE1 reports: no second Sleep.
        window.onLink(false)
        window.onLink(true)
        window.onMachineState(asleep = false)
        window.check()
        assertEquals(1, port.sleeps)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
    }

    @Test
    fun sleep_now_on_an_asleep_de1_ends_at_once() {
        awake()
        port.sleepAnswer = HeadlessOutcome.ALREADY_THERE
        window.sleepNow(window.windowId)
        assertEquals(1, port.sleeps)
        assertNull(window.phase)
    }

    @Test
    fun row21_sleep_now_sleeps_through_the_core_and_ends() {
        awake()
        window.sleepNow(window.windowId + 1) // a stale action
        assertEquals(0, port.sleeps)
        window.sleepNow(window.windowId)
        assertEquals(1, port.sleeps)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        window.onMachineState(asleep = true)
        assertNull(window.phase)
    }

    @Test
    fun sleep_now_on_a_busy_de1_says_so_and_keeps_the_window() {
        awake()
        port.sleepAnswer = HeadlessOutcome.BUSY
        window.sleepNow(window.windowId)
        assertEquals(WindowNotice.Busy, port.notices.single())
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
    }

    @Test
    fun the_core_sleeps_it_and_the_ceiling_only_reports_a_de1_still_awake() {
        awake()
        port.due = port.clock + 30 * MIN
        window.check()
        assertEquals("Ready · sleeps at T${port.wallNow() + 30 * MIN}", port.view?.title)
        port.clock += 30 * MIN + HeadlessWindow.CEILING_SLACK_MS - 1
        window.check()
        assertEquals(HeadlessWindow.Phase.Awake, window.phase, "the shell keeps no sleep timer")
        assertEquals(0, port.sleeps)
        port.clock += 1
        window.check()
        assertNull(window.phase)
        assertEquals(WindowNotice.StillAwake, port.notices.single())
        assertEquals(0, port.sleeps, "the ceiling never writes Sleep")
    }

    @Test
    fun keep_awake_is_use_and_shows_the_new_sleep_time() {
        awake()
        port.due = port.clock + 5 * MIN
        window.check()
        port.clock += 4 * MIN
        window.keepAwake(window.windowId)
        assertEquals(1, port.keepAwakes)
        assertEquals("Ready · sleeps at T${port.wallNow() + 30 * MIN}", port.view?.title)
        window.keepAwake(window.windowId + 1)
        assertEquals(1, port.keepAwakes, "a stale action does nothing")
    }

    @Test
    fun the_backstop_and_wake_lock_follow_the_ceiling() {
        awake()
        port.due = port.clock + 30 * MIN
        window.check()
        val ceiling = port.clock + 30 * MIN + HeadlessWindow.CEILING_SLACK_MS
        assertEquals(window.windowId to ceiling, port.backstop)
        assertEquals(ceiling + HeadlessWindow.REARM_SLACK_MS, port.wakeLockUntil)
    }

    @Test
    fun a_stale_backstop_does_nothing() {
        awake()
        val first = window.windowId
        window.onMachineState(asleep = true)
        startWake(built = false)
        window.onBackstop(first)
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
        assertTrue(window.windowId != first)
    }

    @Test
    fun opening_crema_detaches_and_the_end_keeps_the_session() {
        awake()
        assertTrue(window.unattended)
        window.onAppForeground()
        assertFalse(window.unattended)
        assertTrue(window.live, "the leg stays until the DE1 sleeps")
        window.onMachineState(asleep = true)
        assertEquals(listOf("startLeg", "cancelActions", "stopLeg"), port.calls)
    }

    @Test
    fun a_wake_not_yet_sent_at_detach_goes_out_once_attended() {
        startWake()
        window.onAppForeground()
        window.onLink(true)
        window.onLink(true)
        assertEquals(listOf(false), port.wakes)
    }

    @Test
    fun a_window_on_a_session_it_did_not_build_only_drops_its_leg() {
        startWake(built = false)
        window.onLink(true)
        window.onMachineState(asleep = false)
        window.onMachineState(asleep = true)
        assertEquals("stopLeg", port.calls.last())
        assertFalse("endSession" in port.calls)
    }

    @Test
    fun with_crema_open_there_is_no_window_only_the_gated_wake() {
        window.start(WindowReason.WidgetWake, builtSession = false, appInFront = true)
        assertNull(window.phase)
        assertEquals(listOf(false), port.wakes)
        assertTrue(port.calls.isEmpty(), "no leg, no session end")
    }

    @Test
    fun a_scheduled_wake_never_writes_one_itself() {
        startWake(WindowReason.ScheduledWake(occurrenceLocalMs = 0))
        window.onLink(true)
        window.onMachineState(asleep = true)
        assertTrue(port.wakes.isEmpty())
        window.onScheduleWoke() // the core schedule's wake
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        window.onMachineState(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        assertTrue(port.wakes.isEmpty())
    }

    @Test
    fun a_scheduled_receipt_waits_for_both_service_and_hydration_and_cannot_be_replaced() {
        val receipt = WakeAlarmToken("revision", "02:00:00:00:00:01", 1u, WakeInstant(0, port.wallNow()))
        port.preflight = Preflight.Wait
        port.leg = LegStart.Pending
        startWake(WindowReason.ScheduledWake(0, receipt))
        window.onLink(true)
        assertFalse(window.scheduleReady)
        assertFalse(port.view!!.turnOffSchedule, "don't offer an action before settings hydrate")
        window.onServiceForeground(true)
        assertFalse(window.scheduleReady)
        port.preflight = Preflight.Ok
        window.check()
        assertTrue(window.scheduleReady)
        assertTrue(port.view!!.turnOffSchedule)
        val binding = requireNotNull(window.actionBinding)
        assertTrue(window.canTurnOffSchedule(binding))
        assertEquals(receipt.generation, binding.scheduleRevision)
        assertFalse(window.canTurnOffSchedule(binding.copy(identity = "other-window")))
        assertFalse(window.canTurnOffSchedule(binding.copy(scheduleRevision = "later")))
        startWake(WindowReason.ScheduledWake(0, receipt.copy(generation = "later")))
        assertEquals(receipt, window.scheduledReceipt)
        window.onScheduleWoke()
        assertFalse(window.scheduleReady)
        assertTrue(port.wakes.isEmpty())
        assertEquals(0, port.sleeps)
    }

    @Test
    fun scheduled_window_actions_are_revoked_at_end_and_bound_to_each_window_lifetime() {
        val receipt = WakeAlarmToken("revision", "02:00:00:00:00:01", 1u, WakeInstant(0, port.wallNow()))
        startWake(WindowReason.ScheduledWake(0, receipt))
        val first = requireNotNull(window.actionBinding)
        assertEquals(first, port.view?.actionBinding)
        window.onLink(true)
        window.onScheduleWoke()
        window.onMachineState(asleep = false)
        window.onMachineState(asleep = true)
        assertEquals(first, port.cancelled.single())
        assertNull(port.view)
        assertNull(window.actionBinding)
        assertFalse(window.canTurnOffSchedule(first))
        startWake(WindowReason.ScheduledWake(0, receipt), built = false)
        val second = requireNotNull(window.actionBinding)
        assertTrue(first.identity != second.identity)
        assertTrue(window.canTurnOffSchedule(second))
    }

    @Test
    fun scheduled_reason_diagnostics_use_only_the_fixed_label() {
        val receipt = WakeAlarmToken("private-revision", "02:00:00:00:00:01", 1u, WakeInstant(123456789, port.wallNow()))
        val reason = WindowReason.ScheduledWake(123456789, receipt)
        startWake(reason)
        startWake(reason)
        assertTrue(port.logs.any { it.endsWith("started: Scheduled wake") })
        assertTrue(port.logs.any { it == "Headless window: already running (Scheduled wake)" })
        val diagnostics = port.logs.joinToString("\n") + reason + receipt + window.actionBinding
        assertFalse(diagnostics.contains(receipt.address))
        assertFalse(diagnostics.contains(receipt.generation))
        assertFalse(diagnostics.contains("123456789"))
        assertFalse(diagnostics.contains(requireNotNull(window.actionBinding).identity))
    }

    @Test
    fun a_late_scheduled_receipt_does_not_get_a_fresh_connection_timeout() {
        val remaining = 30_000L
        val receipt = WakeAlarmToken("revision", "02:00:00:00:00:01", 1u,
            WakeInstant(0, port.wallNow() - WakeAlarmTimes.grace + remaining))
        port.leg = LegStart.Pending
        startWake(WindowReason.ScheduledWake(0, receipt))
        port.clock += 5_000L
        window.onServiceForeground(true)
        port.clock += remaining - 5_000L
        window.onLink(true)
        assertFalse(window.live)
        assertFalse(window.scheduleReady)
        assertTrue(port.wakes.isEmpty())
    }

    @Test
    fun a_scheduled_wake_the_core_never_sends_ends_quietly() {
        startWake(WindowReason.ScheduledWake(occurrenceLocalMs = 0))
        window.onLink(true)
        window.onMachineState(asleep = false) // already awake: the core sends nothing
        port.clock += HeadlessWindow.WAKING_TIMEOUT_MS
        window.check()
        assertNull(window.phase)
        assertTrue(port.notices.isEmpty())
    }

    @Test
    fun a_second_start_is_absorbed() {
        awake()
        val id = window.windowId
        startWake()
        assertEquals(id, window.windowId)
        assertEquals(1, port.wakes.size)
        window.start(WindowReason.WidgetSleep, builtSession = false, appInFront = false)
        assertEquals(1, port.sleeps, "a sleep while awake is Sleep now")
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
    }

    @Test
    fun the_end_is_latched() {
        awake()
        window.onMachineState(asleep = true)
        window.onMachineState(asleep = true)
        window.check()
        assertEquals(1, port.calls.count { it == "endSession" })
        assertEquals(1, port.calls.count { it == "cancelActions" })
    }

    private companion object {
        const val MIN = 60_000L
    }
}
