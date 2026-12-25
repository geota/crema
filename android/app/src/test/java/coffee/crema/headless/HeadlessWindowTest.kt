package coffee.crema.headless

import coffee.crema.core.HeadlessOutcome
import coffee.crema.core.PowerEnd
import coffee.crema.core.PowerStatus
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The headless window's state machine (#821; session-holder deep dive §7.3
 * and §7.6 rows 13, 14, 17, 18, 21), on a fake clock and a fake session
 * whose core keeps a small model of the one power intent
 * (`core/de1-app/src/power.rs`; the real core's rules are tested there, and
 * the window on the real core in `HeadlessWindowSessionTest`).
 */
class HeadlessWindowTest {

    private class FakePort : WindowPort {
        var clock = 1_000_000L
        var preflight: Preflight = Preflight.Ok
        var leg = LegStart.Running
        var due: Long? = null
        var keepAwakes = 0
        val notices = mutableListOf<WindowNotice>()
        val calls = mutableListOf<String>()
        var view: WindowView? = null
        var wakeLockUntil: Long? = null
        var backstop: Pair<Int, Long>? = null
        var legOn = false

        override fun now() = clock
        override fun wallNow() = 1_700_000_000_000L + clock
        override fun timeLabel(wallMs: Long) = "T$wallMs"
        override fun preflight() = preflight
        override fun de1Ready() = linkReady
        override fun startLeg(): LegStart {
            calls += "startLeg"
            legOn = leg != LegStart.Refused
            return leg
        }
        override fun stopLeg() {
            calls += "stopLeg"
            legOn = false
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
        override fun armBackstop(windowId: Int, atMs: Long) {
            backstop = windowId to atMs
        }
        override fun cancelBackstop() {
            calls += "cancelBackstop"
            backstop = null
        }
        override fun notice(notice: WindowNotice) {
            notices += notice
        }
        override fun endSession() {
            calls += "endSession"
            legOn = false
        }
        override fun log(line: String) = Unit

        // ── The core's one power intent, modelled ──────────────────────

        /** A READY link, as the core sees it. */
        var linkReady = false

        /** The DE1's last report on this link; null before one. */
        var asleep: Boolean? = null

        /** What the fence answers in place of a write while set:
         *  FIRMWARE_UPDATE refuses; BUSY and NOT_READY wait. */
        var fence: HeadlessOutcome? = null

        private class Intent(val id: UInt, val sleep: Boolean, val guarded: Boolean) {
            var sent = false
            var sentOnLink = false
            var bound = false
        }

        private var intent: Intent? = null
        private var seq = 0u
        private val ends = mutableMapOf<UInt, PowerEnd>()

        /** A write waits for its report. */
        private var inFlight = false

        /** The last command on its way, until the DE1 shows it: true a
         *  sleep, false a wake. An intent the other way waits it out. */
        private var flight: Boolean? = null

        /** The receipt still holds (the live authority's part of
         *  [authorized]; the link's part is [linkReady]). */
        var receiptValid = true

        /** The asks: a wake's `unattended`. */
        val wakes = mutableListOf<Boolean>()

        /** The sleep asks. */
        var sleeps = 0
        val admitReceipts = mutableListOf<coffee.crema.ShotSleepReceipt?>()
        val untils = mutableListOf<Long?>()

        /** What reached the DE1, in order. */
        val writes = mutableListOf<String>()
        val cancels = mutableListOf<UInt>()

        override fun wake(unattended: Boolean, untilMs: Long?): Ask {
            wakes += unattended
            untils += untilMs
            return ask(sleep = false)
        }

        /** The schedule's hand-overs, by occurrence. */
        val scheduleAsks = mutableListOf<Long>()

        /** The core finds the occurrence due (else Gone). */
        var scheduleDue = true

        /** The core's latch: occurrences already asked. */
        private val latched = mutableSetOf<Long>()
        private var scheduleIntent: Pair<Long, UInt>? = null

        /** The core's `schedule_alarm`: the schedule's standing wake for
         *  the occurrence, else a new wake ask once per occurrence. */
        override fun scheduleWake(ticket: coffee.crema.core.ScheduleTicket): Ask {
            val occurrenceLocalMs = ticket.occurrenceMs
            scheduleAsks += occurrenceLocalMs
            scheduleIntent?.takeIf { it.first == occurrenceLocalMs && intent?.id == it.second }?.let {
                return Ask(admit(prepared = false), intent?.id)
            }
            if (!scheduleDue || !latched.add(occurrenceLocalMs)) return Ask(HeadlessOutcome.GONE, null)
            return ask(sleep = false).also { a -> a.intent?.let { scheduleIntent = occurrenceLocalMs to it } }
        }

        override fun sleep(untilMs: Long?): Ask {
            sleeps++
            untils += untilMs
            return ask(sleep = true)
        }

        /** As the session's: READY to the receipt's machine, and the
         *  receipt still the live one. */
        override fun authorized(receipt: coffee.crema.ShotSleepReceipt) = receiptValid && linkReady

        override fun admitSleep(intent: UInt, token: String, receipt: coffee.crema.ShotSleepReceipt?): HeadlessOutcome {
            admitReceipts += receipt
            val current = this.intent
            if (current == null || current.id != intent || !current.sleep) {
                return if (ends[intent] is PowerEnd.Answered) HeadlessOutcome.ALREADY_THERE else HeadlessOutcome.GONE
            }
            return admit(prepared = true)
        }

        override fun status(intent: UInt): PowerStatus {
            this.intent?.takeIf { it.id == intent }?.let { return if (it.sent) PowerStatus.Sent else PowerStatus.Waiting }
            return ends[intent]?.let { PowerStatus.Ended(it) } ?: PowerStatus.Unknown
        }

        override fun cancel(intent: UInt) {
            cancels += intent
            if (this.intent?.id == intent) end(PowerEnd.Cancelled)
        }

        fun statusOf(id: UInt) = status(id)

        val intentId: UInt? get() = intent?.id

        private fun end(why: PowerEnd) {
            intent?.let { ends[it.id] = why }
            intent = null
        }

        /** Every ask its own id; the same way inherits what went out. */
        private fun ask(sleep: Boolean): Ask {
            val prev = intent
            if (prev != null) end(PowerEnd.Superseded)
            intent = Intent(++seq, sleep, guarded = sleep).apply {
                bound = linkReady
                if (prev != null && prev.sleep == sleep) {
                    sent = prev.sent
                    sentOnLink = prev.sentOnLink
                    bound = prev.bound || bound
                }
            }
            val outcome = admit(prepared = false)
            return Ask(outcome, intent?.id)
        }

        private fun behind(i: Intent) = flight != null && flight != i.sleep

        private fun admit(prepared: Boolean): HeadlessOutcome {
            val i = intent ?: return HeadlessOutcome.GONE
            val state = asleep
            if (!linkReady || state == null) return HeadlessOutcome.NOT_READY
            if (fence == HeadlessOutcome.FIRMWARE_UPDATE) return HeadlessOutcome.FIRMWARE_UPDATE
            if (!behind(i) && state == i.sleep) {
                end(PowerEnd.Answered(i.sent))
                return HeadlessOutcome.ALREADY_THERE
            }
            if (behind(i) || i.sentOnLink || inFlight) return HeadlessOutcome.NOT_READY
            fence?.let { return it }
            if (i.guarded && !prepared) return HeadlessOutcome.NOT_READY
            i.sent = true
            i.sentOnLink = true
            i.bound = true
            inFlight = true
            flight = i.sleep
            writes += if (i.sleep) "sleep" else "wake"
            return HeadlessOutcome.SENT
        }

        /** The core's side of a state report, before the window hears it. */
        fun report(nowAsleep: Boolean) {
            val prev = asleep
            asleep = nowAsleep
            inFlight = false
            val landed = flight == nowAsleep
            if (landed) flight = null
            intent?.let { i ->
                i.bound = true
                if (behind(i)) return@let
                when {
                    nowAsleep == i.sleep -> end(PowerEnd.Answered(i.sent))
                    !landed && !i.sleep && prev == false && nowAsleep -> end(PowerEnd.Overruled)
                }
            }
            admit(prepared = false)
        }

        /** The idle timer ran out: the core's own Sleep is on its way. */
        fun idleSleep() {
            inFlight = true
            flight = true
            writes += "sleep"
        }

        /** A schedule's sleep time: the core's newest ask, whatever stood. */
        fun scheduledSleep() {
            if (intent != null) end(PowerEnd.Superseded)
            intent = Intent(++seq, sleep = true, guarded = false)
            admit(prepared = false)
        }

        /** The core's side of the link: a drop ends a sleep bound to it; a
         *  wake waits for the next (a sent one goes out once more). */
        fun link(ready: Boolean) {
            linkReady = ready
            if (ready) return
            asleep = null
            inFlight = false
            flight = null
            val i = intent ?: return
            if (!i.bound) return
            if (!i.sleep) {
                i.sentOnLink = false
                i.bound = false
            } else {
                end(PowerEnd.LinkLost)
            }
        }

        /** Someone at Crema's screen: the core drops a pending sleep. */
        fun attend() {
            if (intent?.sleep == true) end(PowerEnd.Attended)
        }
    }

    private val port = FakePort()
    private val window = HeadlessWindow(port)

    private fun link(ready: Boolean) {
        port.link(ready)
        window.onLink(ready)
    }

    private fun report(asleep: Boolean) {
        port.report(asleep)
        window.onMachineState(asleep)
    }

    private fun receipt(token: String = "test-token") = coffee.crema.ShotSleepReceipt(
        token, "shot:01919999-0000-7000-8000-000000000001",
        coffee.crema.NoticeMachine("02:00:00:00:00:01", "normal"),
    )

    /** A schedule alarm's ticket for occurrence [occurrence]. */
    private fun ticket(occurrence: Long) = coffee.crema.core.ScheduleTicket(occurrence, occurrence, 1uL, "02:00:00:00:00:01")

    private fun startWake(reason: WindowReason = WindowReason.WidgetWake, built: Boolean = true) =
        window.start(reason, builtSession = built, appInFront = false)

    private fun ask(reason: WindowReason) = window.start(reason, builtSession = true, appInFront = false)

    /** A wake window whose DE1 woke from its wake. */
    private fun awake() {
        startWake()
        link(true)
        report(asleep = true)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
    }

    @Test fun notificationSleepForwardsItsReceiptWhenCremaIsOpen() {
        val binding = receipt()
        port.link(true)
        port.report(false)
        window.start(WindowReason.NotificationAction(binding), builtSession = false, appInFront = true)
        assertEquals(binding, port.admitReceipts.single())
        assertEquals(listOf("sleep"), port.writes)
        assertFalse(window.live)
    }

    @Test fun notificationSleepRechecksPreflightWhenAssociationChangesWhileConnecting() {
        val binding = receipt()
        window.start(WindowReason.NotificationAction(binding), builtSession = true, appInFront = false)
        assertEquals(binding, window.notificationReceipt)
        port.preflight = Preflight.Fail("Machine association changed")
        link(true)
        assertTrue(port.writes.isEmpty())
        assertFalse(window.live)
        assertEquals(1, port.cancels.size, "the window's end withdraws its ask")
    }

    /** #1027b review 1: a Sleep now tapped while the DE1 is disconnected
     *  is asked at once and waits for READY (its authorization is checked
     *  at admission, never at the ask), instead of failing on the spot. */
    @Test fun notificationSleepForwardsItsReceiptAfterConnectionWait() {
        val binding = receipt()
        window.start(WindowReason.NotificationAction(binding), builtSession = true, appInFront = false)
        assertEquals(1, port.sleeps, "asked at once")
        assertTrue(port.admitReceipts.isEmpty(), "not admitted before its machine is READY")
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase, "waiting, not failed")
        assertTrue(port.notices.isEmpty())
        assertTrue(port.writes.isEmpty())
        link(true)
        report(asleep = false)
        assertEquals(listOf("sleep"), port.writes)
        assertTrue(port.admitReceipts.isNotEmpty() && port.admitReceipts.all { it == binding }, "admitted with its receipt")
    }

    /** A receipt that no longer holds is never admitted, link or not. */
    @Test fun aNotificationSleepWhoseReceiptLapsedIsNeverAdmitted() {
        val binding = receipt()
        window.start(WindowReason.NotificationAction(binding), builtSession = true, appInFront = false)
        port.receiptValid = false
        link(true)
        report(asleep = false)
        port.clock += HeadlessWindow.SLEEP_CONNECT_TIMEOUT_MS
        window.check()
        assertTrue(port.admitReceipts.isEmpty())
        assertTrue(port.writes.isEmpty())
        assertFalse(window.live)
        // The same with Crema open.
        val open = FakePort().apply {
            link(true)
            report(false)
            receiptValid = false
        }
        HeadlessWindow(open).start(WindowReason.NotificationAction(binding), builtSession = false, appInFront = true)
        assertTrue(open.admitReceipts.isEmpty())
        assertTrue(open.writes.isEmpty())
        assertNull(open.intentId, "nothing left standing that nobody admits")
    }

    @Test
    fun row13_a_wake_window_connects_wakes_once_and_ends_when_the_de1_sleeps() {
        startWake()
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
        assertEquals("Waking your DE1", port.view?.title)
        assertEquals(listOf(true), port.wakes, "one unattended ask, at once")
        assertTrue(port.writes.isEmpty(), "no write before the link is ready")
        link(true)
        report(asleep = true)
        assertEquals(listOf("wake"), port.writes)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        assertTrue(port.view!!.actions, "Sleep now, Keep awake, Open")
        report(asleep = true)
        assertNull(window.phase)
        assertEquals(listOf("startLeg", "cancelBackstop", "endSession"), port.calls)
        assertTrue(port.notices.isEmpty())
    }

    @Test
    fun the_wake_waits_in_the_core_until_admitted() {
        port.fence = HeadlessOutcome.NOT_READY
        startWake()
        link(true)
        report(asleep = true)
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
        port.fence = null
        report(asleep = true)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        assertEquals(1, port.wakes.size, "asked once")
        assertEquals(listOf("wake"), port.writes)
    }

    /** One wake per link: a wake lost with its link goes out once more on
     *  the next, never a third time. */
    @Test
    fun a_wake_lost_with_its_link_goes_out_once_more_at_most() {
        startWake()
        link(true)
        report(asleep = true)
        link(false)
        link(true)
        report(asleep = true)
        assertEquals(listOf("wake", "wake"), port.writes)
        link(false)
        link(true)
        report(asleep = true)
        window.check()
        assertEquals(1, port.wakes.size)
        assertTrue(window.wakeSent)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
    }

    @Test
    fun an_awake_de1_gets_no_wake_and_no_sleep_duty() {
        startWake()
        link(true)
        report(asleep = false)
        assertNull(window.phase)
        assertTrue(port.writes.isEmpty())
        assertTrue(port.notices.isEmpty())
        assertEquals("endSession", port.calls.last())
    }

    @Test
    fun row14_an_unreachable_de1_gives_up_after_ten_minutes() {
        startWake()
        assertEquals(port.clock + HeadlessWindow.FOREGROUND_TIMEOUT_MS + HeadlessWindow.CONNECT_TIMEOUT_MS, port.untils.single())
        port.clock += HeadlessWindow.CONNECT_TIMEOUT_MS - 1
        window.check()
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
        port.clock += 1
        window.check()
        assertNull(window.phase)
        assertEquals(1, port.notices.size)
        assertTrue(port.notices.single() is WindowNotice.Unreachable)
        assertEquals("endSession", port.calls.last())
        assertEquals(1, port.cancels.size, "its ask withdrawn")
    }

    @Test
    fun row17_a_firmware_flash_refuses_the_wake() {
        port.link(true)
        port.report(true)
        port.fence = HeadlessOutcome.FIRMWARE_UPDATE
        startWake()
        assertNull(window.phase)
        assertEquals(1, port.wakes.size, "no retry")
        assertTrue(port.writes.isEmpty())
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
    }

    @Test
    fun row18_a_refused_foreground_start_ends_with_a_notice() {
        port.leg = LegStart.Refused
        startWake()
        assertNull(window.phase)
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
        assertEquals("endSession", port.calls.last())
        assertTrue(port.wakes.isEmpty(), "nothing asked")
    }

    @Test
    fun row18_startForeground_failing_ends_with_a_notice() {
        port.leg = LegStart.Pending
        startWake()
        window.onServiceForeground(false)
        assertNull(window.phase)
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
        assertEquals(1, port.cancels.size, "its ask withdrawn")
    }

    /** The ask is the core's from the start; the window moves on once the
     *  service is in the foreground. */
    @Test
    fun the_ask_is_recorded_before_the_service_is_in_the_foreground() {
        port.leg = LegStart.Pending
        startWake()
        assertEquals(listOf(true), port.wakes)
        link(true)
        report(asleep = true)
        assertEquals(listOf("wake"), port.writes, "the core sends it when it can")
        assertEquals(HeadlessWindow.Phase.Starting, window.phase)
        window.onServiceForeground(true)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        assertEquals(1, port.wakes.size)
    }

    @Test
    fun a_service_that_never_confirms_ends_the_window() {
        port.leg = LegStart.Pending
        startWake()
        port.clock += HeadlessWindow.FOREGROUND_TIMEOUT_MS
        window.check()
        assertNull(window.phase)
        assertEquals(1, port.cancels.size)
    }

    @Test
    fun a_failed_preflight_ends_before_the_service_starts() {
        port.preflight = Preflight.Fail("Bluetooth is off.")
        startWake()
        assertNull(window.phase)
        assertFalse("startLeg" in port.calls)
        assertTrue(port.wakes.isEmpty())
        assertEquals(WindowNotice.CouldNotWake("Bluetooth is off."), port.notices.single())
    }

    @Test
    fun a_preflight_still_loading_is_asked_again() {
        port.preflight = Preflight.Wait
        startWake()
        link(true)
        port.preflight = Preflight.Fail("No DE1 is paired.")
        window.check()
        assertNull(window.phase)
        assertTrue(port.writes.isEmpty())
        assertEquals(WindowNotice.CouldNotWake("No DE1 is paired."), port.notices.single())
        assertEquals(1, port.cancels.size)
    }

    @Test
    fun a_wake_the_de1_never_answers_ends_after_a_minute() {
        startWake()
        link(true)
        report(asleep = true)
        port.clock += HeadlessWindow.WAKING_TIMEOUT_MS
        window.check()
        assertNull(window.phase)
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
    }

    /** The #952 review's case: the link drops right after the wake and
     *  comes back after the waking minute with the DE1 awake. The window
     *  stays to see the core's capped sleep instead of ending the session
     *  on a DE1 its wake left awake. */
    @Test
    fun a_link_drop_after_the_wake_waits_for_the_reconnect() {
        startWake()
        link(true)
        report(asleep = true)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        assertFalse(port.view!!.actions, "no actions the core can't take yet")
        link(false)
        port.clock += 5 * MIN
        window.check()
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        link(true)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        assertTrue(port.view!!.actions)
        assertEquals(listOf("wake"), port.writes, "still one wake")
        port.due = port.clock + 120 * MIN
        port.clock += 120 * MIN
        window.check()
        report(asleep = true)
        assertNull(window.phase)
        assertTrue(port.notices.isEmpty())
        assertEquals("endSession", port.calls.last())
    }

    @Test
    fun a_reconnect_to_a_de1_still_asleep_gives_up_a_minute_later() {
        startWake()
        link(true)
        report(asleep = true)
        link(false)
        port.clock += 3 * MIN
        link(true)
        report(asleep = true)
        assertEquals(listOf("wake", "wake"), port.writes, "once more on the new link")
        port.clock += HeadlessWindow.WAKING_TIMEOUT_MS - 1
        window.check()
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        port.clock += 1
        window.check()
        assertNull(window.phase)
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
    }

    @Test
    fun a_link_that_never_comes_back_gives_up_ten_minutes_after_the_wake() {
        startWake()
        link(true)
        report(asleep = true)
        val wokeAt = port.clock
        link(false)
        port.clock = wokeAt + HeadlessWindow.CONNECT_TIMEOUT_MS - 1
        window.check()
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        port.clock = wokeAt + HeadlessWindow.CONNECT_TIMEOUT_MS
        window.check()
        assertNull(window.phase)
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
    }

    /** A reconnect late in the ten-minute wait still gets a full minute
     *  for the DE1's report. */
    @Test
    fun a_late_reconnect_gets_a_full_minute_for_the_report() {
        startWake()
        link(true)
        report(asleep = true)
        val wokeAt = port.clock
        link(false)
        port.clock = wokeAt + HeadlessWindow.CONNECT_TIMEOUT_MS - 10_000
        val back = port.clock
        link(true)
        port.clock = back + HeadlessWindow.WAKING_TIMEOUT_MS - 1
        window.check()
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        assertTrue(port.notices.isEmpty())
        assertEquals(listOf("wake"), port.writes)
    }

    /** A flapping link: only a reconnect inside the ten-minute wait gets
     *  the minute, so the window ends by the wait plus one minute. */
    @Test
    fun a_flapping_link_gives_up_a_minute_after_the_wait_at_most() {
        startWake()
        link(true)
        report(asleep = true)
        val wokeAt = port.clock
        link(false)
        port.clock = wokeAt + HeadlessWindow.CONNECT_TIMEOUT_MS - 1
        val lastMinute = port.clock + HeadlessWindow.WAKING_TIMEOUT_MS
        link(true)
        link(false)
        // Past the wait: these reconnects move nothing on.
        port.clock = wokeAt + HeadlessWindow.CONNECT_TIMEOUT_MS + 30_000
        link(true)
        link(false)
        link(true)
        port.clock = lastMinute - 1
        window.check()
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        port.clock = lastMinute
        window.check()
        assertNull(window.phase)
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
        assertEquals(listOf("wake"), port.writes)
    }

    @Test
    fun a_widget_sleep_sleeps_and_ends_on_the_report() {
        window.start(WindowReason.WidgetSleep, builtSession = true, appInFront = false)
        assertEquals("Putting your DE1 to sleep", port.view?.title)
        assertEquals(1, port.sleeps)
        link(true)
        report(asleep = false)
        assertEquals(listOf("sleep"), port.writes, "through the window's admission")
        assertTrue(port.wakes.isEmpty())
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        report(asleep = true)
        assertNull(window.phase)
    }

    @Test
    fun a_widget_sleep_on_a_busy_de1_says_so_and_ends() {
        port.fence = HeadlessOutcome.BUSY
        window.start(WindowReason.WidgetSleep, builtSession = true, appInFront = false)
        link(true)
        report(asleep = false)
        assertNull(window.phase)
        assertEquals(WindowNotice.Busy, port.notices.single())
        assertTrue(port.writes.isEmpty())
        assertEquals(1, port.cancels.size, "nothing of it goes out later")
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
        link(true)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        port.clock += HeadlessWindow.SLEEP_CONFIRM_MS - 1
        window.check()
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase, "not before the minute")
        port.clock += 1
        window.check()
        assertNull(window.phase, "the Sleeping deadline ends it")
        assertEquals(listOf<WindowNotice>(WindowNotice.SleepUnconfirmed), port.notices)
        assertEquals(listOf("endSession"), port.calls.filter { it == "endSession" })
    }

    /** Said only for a Sleep a person asked for, and only with nobody in Crema. */
    @Test
    fun an_unconfirmed_sleep_nobody_waits_for_is_not_said() {
        for (backstop in listOf(true, false)) {
            port.link(false)
            window.start(if (backstop) WindowReason.SleepBackstop else WindowReason.WidgetSleep, builtSession = true, appInFront = false)
            link(true)
            report(asleep = false)
            assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
            if (!backstop) window.onAppForeground()
            port.clock += HeadlessWindow.SLEEP_CONFIRM_MS
            window.check()
            assertNull(window.phase)
            assertTrue(port.notices.isEmpty(), "backstop=$backstop: ${port.notices}")
        }
    }

    /** The link was READY before the window started: its first drop is a
     *  drop, and the Wake behind the Sleep gets its ten minutes. */
    @Test
    fun a_window_on_a_ready_link_sees_its_first_drop() {
        port.link(true)
        port.report(false)
        ask(WindowReason.WidgetSleep)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        ask(WindowReason.WidgetWake)
        link(false)
        port.clock += HeadlessWindow.SLEEP_CONFIRM_MS * 2
        window.check()
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase, "still waiting for the link")
        link(true)
        report(asleep = true)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
    }

    /** Its DE1 forgotten or replaced, a window ends in every phase; it says
     *  so only for an ask on its way with nobody in Crema. */
    @Test
    fun a_window_ends_when_its_de1_is_gone() {
        for (sleep in listOf(false, true)) {
            port.link(false)
            ask(if (sleep) WindowReason.WidgetSleep else WindowReason.WidgetWake)
            assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
            window.onDe1Gone()
            assertNull(window.phase)
            assertNull(port.intentId)
            assertEquals(sleep, port.notices.single() is WindowNotice.CouldNotSleep)
            port.notices.clear()
        }
        startWake()
        window.onAppForeground()
        window.onDe1Gone()
        assertNull(window.phase)
        startWake()
        link(true)
        report(asleep = true)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        window.onDe1Gone()
        assertNull(window.phase)
        assertTrue(port.notices.isEmpty())
        window.onDe1Gone()
    }

    @Test
    fun a_widget_sleep_on_an_asleep_de1_ends_at_once() {
        window.start(WindowReason.WidgetSleep, builtSession = true, appInFront = false)
        link(true)
        report(asleep = true)
        assertEquals(1, port.sleeps)
        assertTrue(port.writes.isEmpty())
        assertNull(window.phase)
        assertTrue(port.notices.isEmpty())
    }

    /** A Sleep is never sent twice (decaid): the link dropping before the
     *  DE1 reports drops it, and the window ends quietly (it may have
     *  landed); the reconnect gets no second Sleep. */
    @Test
    fun a_sleep_window_sends_one_sleep_whatever_the_link_does() {
        window.start(WindowReason.WidgetSleep, builtSession = true, appInFront = false)
        link(true)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        link(false)
        assertNull(window.phase)
        assertTrue(port.notices.isEmpty())
        port.link(true)
        port.report(false)
        assertEquals(listOf("sleep"), port.writes)
    }

    @Test
    fun sleep_now_on_an_asleep_de1_ends_at_once() {
        awake()
        port.report(true) // the core has the Sleep report, the window not yet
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
        assertEquals(listOf("wake", "sleep"), port.writes)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        report(asleep = true)
        assertNull(window.phase)
    }

    @Test
    fun sleep_now_on_a_busy_de1_says_so_and_keeps_the_window() {
        awake()
        port.fence = HeadlessOutcome.BUSY
        window.sleepNow(window.windowId)
        assertEquals(WindowNotice.Busy, port.notices.single())
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        port.fence = null
        window.check()
        assertEquals(listOf("wake"), port.writes, "withdrawn, never sent later")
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

    /** #1015: the core's Sleep went out at its time and the DE1 stayed
     *  awake; the core counts down again. The window keeps the old ceiling
     *  (no new wake lock or backstop past it) and ends there, "still awake".
     *  The user's Keep awake moves it again. */
    @Test
    fun an_unconfirmed_idle_sleep_does_not_rearm_the_window() {
        awake()
        port.due = port.clock + 30 * MIN
        window.check()
        val ceiling = port.clock + 30 * MIN + HeadlessWindow.CEILING_SLACK_MS
        port.clock += 30 * MIN
        port.due = port.clock + 60 * MIN // fired, not confirmed: counted down again
        window.check()
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        assertEquals(window.windowId to ceiling, port.backstop, "the backstop stays at the old ceiling")
        port.clock = ceiling
        window.check()
        assertNull(window.phase)
        assertEquals(WindowNotice.StillAwake, port.notices.single())
        assertEquals(0, port.sleeps)
    }

    @Test
    fun keep_awake_after_an_unconfirmed_idle_sleep_moves_the_ceiling() {
        awake()
        port.due = port.clock + 30 * MIN
        window.check()
        port.clock += 30 * MIN
        port.due = port.clock + 60 * MIN
        window.check()
        window.keepAwake(window.windowId)
        port.due = port.clock + 30 * MIN
        window.check()
        assertEquals(window.windowId to port.clock + 30 * MIN + HeadlessWindow.CEILING_SLACK_MS, port.backstop)
        port.clock += 20 * MIN
        window.check()
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
    }

    @Test
    fun keep_awake_is_the_users_wake_and_shows_the_new_sleep_time() {
        awake()
        port.due = port.clock + 5 * MIN
        window.check()
        port.clock += 4 * MIN
        window.keepAwake(window.windowId)
        assertEquals(1, port.keepAwakes)
        assertEquals(listOf(true, false), port.wakes, "a newer ask: the user's wake")
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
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

    /** #1029 (1027-12): the ceiling moved on by less than the slack, so the
     *  armed backstop stayed; when that one fires early it is used up, and
     *  the window arms one for the deadline it has now. */
    @Test
    fun a_backstop_that_fired_early_is_armed_again() {
        awake()
        port.due = port.clock + 30 * MIN
        window.check()
        val ceiling = port.clock + 30 * MIN + HeadlessWindow.CEILING_SLACK_MS
        assertEquals(window.windowId to ceiling, port.backstop)
        port.due = port.due!! + 30_000
        window.check()
        assertEquals(window.windowId to ceiling, port.backstop, "a small move keeps the armed one")
        port.clock = ceiling
        window.onBackstop(window.windowId)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase, "the ceiling moved on")
        assertEquals(window.windowId to ceiling + 30_000, port.backstop, "the used-up backstop is armed again")
    }

    @Test
    fun a_stale_backstop_does_nothing() {
        awake()
        val first = window.windowId
        report(asleep = true)
        startWake(built = false)
        window.onBackstop(first)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase, "the new window's wake, sent at once")
        assertTrue(window.windowId != first)
    }

    @Test
    fun opening_crema_detaches_and_the_end_keeps_the_session() {
        awake()
        assertTrue(window.unattended)
        window.onAppForeground()
        assertFalse(window.unattended)
        assertTrue(window.live, "the leg stays until the DE1 sleeps")
        report(asleep = true)
        assertEquals(listOf("startLeg", "cancelBackstop", "stopLeg"), port.calls)
    }

    /** A wake not out yet when Crema opens is asked again as attended (the
     *  same intent), so it gets no unattended cap. */
    @Test
    fun a_wake_not_yet_sent_at_detach_goes_out_once_attended() {
        startWake()
        window.onAppForeground()
        link(true)
        report(asleep = true)
        assertEquals(listOf(true, false), port.wakes)
        assertEquals(listOf("wake"), port.writes)
    }

    @Test
    fun a_window_on_a_session_it_did_not_build_only_drops_its_leg() {
        startWake(built = false)
        link(true)
        report(asleep = true)
        report(asleep = false)
        report(asleep = true)
        assertEquals("stopLeg", port.calls.last())
        assertFalse("endSession" in port.calls)
    }

    @Test
    fun with_crema_open_there_is_no_window_only_the_core_ask() {
        window.start(WindowReason.WidgetWake, builtSession = false, appInFront = true)
        assertNull(window.phase)
        assertEquals(listOf(false), port.wakes)
        assertEquals(listOf<Long?>(null), port.untils, "the core's own minute")
        assertTrue(port.calls.isEmpty(), "no leg, no session end")
    }

    /** B1-4: the alarm's occurrence goes to the core as the schedule's own
     *  ask (never a headless wake), which the core sends on the report. */
    @Test
    fun a_scheduled_wake_is_the_cores_schedule_ask() {
        startWake(WindowReason.ScheduledWake(ticket(7L)))
        assertEquals(listOf(7L), port.scheduleAsks)
        link(true)
        report(asleep = true)
        assertEquals(listOf("wake"), port.writes)
        assertTrue(port.wakes.isEmpty(), "no headless wake of its own")
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        assertEquals(listOf(7L), port.scheduleAsks, "asked once")
    }

    @Test
    fun a_scheduled_wake_the_core_never_sends_ends_quietly() {
        startWake(WindowReason.ScheduledWake(ticket(0)))
        link(true)
        report(asleep = false) // already awake: the core sends nothing
        assertNull(window.phase)
        assertTrue(port.writes.isEmpty())
        assertTrue(port.notices.isEmpty())
    }

    /** Fired already (the tick, or this alarm before) or edited since: the
     *  core asks nothing, and the window ends at once, quietly. */
    @Test
    fun a_scheduled_wake_that_is_not_due_ends_the_window_quietly() {
        port.scheduleDue = false
        startWake(WindowReason.ScheduledWake(ticket(7L)))
        assertNull(window.phase)
        assertTrue(port.notices.isEmpty())
        assertTrue("endSession" in port.calls)
        assertTrue(port.writes.isEmpty())
    }

    /** The core checks the occurrence against the schedule the prefs load
     *  hands it: the hand-over waits for the preflight. */
    @Test
    fun a_scheduled_wake_is_handed_over_once_the_preflight_passes() {
        port.preflight = Preflight.Wait
        startWake(WindowReason.ScheduledWake(ticket(7L)))
        link(true)
        assertTrue(port.scheduleAsks.isEmpty())
        port.preflight = Preflight.Ok
        window.check()
        assertEquals(listOf(7L), port.scheduleAsks)
        report(asleep = true)
        assertEquals(listOf("wake"), port.writes)
        window.check()
        assertEquals(listOf(7L), port.scheduleAsks, "once")
    }

    /** With Crema open there is no window: the occurrence goes to the core,
     *  the same latch as the tick's. */
    @Test
    fun a_scheduled_wake_with_crema_open_is_only_the_core_ask() {
        window.start(WindowReason.ScheduledWake(ticket(7L)), builtSession = false, appInFront = true)
        assertNull(window.phase)
        assertEquals(listOf(7L), port.scheduleAsks)
        assertTrue(port.calls.isEmpty())
    }

    /** B1-swipe: a scheduled wake's notice offers Turn off schedule in every
     *  phase, until Crema is opened; a widget's never does. */
    @Test
    fun turn_off_schedule_is_offered_on_a_scheduled_window_only() {
        startWake(WindowReason.ScheduledWake(ticket(7L)))
        link(true)
        assertEquals(true, port.view?.turnOffSchedule)
        assertTrue(window.scheduledWindow)
        report(asleep = true)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        assertEquals(true, port.view?.turnOffSchedule)
        window.onAppForeground()
        window.check()
        assertEquals(false, port.view?.turnOffSchedule)

        val other = FakePort()
        val widget = HeadlessWindow(other)
        widget.start(WindowReason.WidgetWake, builtSession = true, appInFront = false)
        assertEquals(false, other.view?.turnOffSchedule)
        assertFalse(widget.scheduledWindow)
    }

    @Test
    fun a_second_start_is_an_ask_to_the_window() {
        awake()
        val id = window.windowId
        startWake()
        assertEquals(id, window.windowId)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase, "already awake")
        window.start(WindowReason.WidgetSleep, builtSession = false, appInFront = false)
        assertEquals(1, port.sleeps, "a sleep while awake is Sleep now")
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        assertEquals(listOf("wake", "sleep"), port.writes)
    }

    @Test
    fun the_end_is_latched() {
        awake()
        report(asleep = true)
        report(asleep = true)
        window.check()
        assertEquals(1, port.calls.count { it == "endSession" })
        assertEquals(1, port.calls.count { it == "cancelBackstop" })
    }

    // ── A Wake asked while a Sleep is on its way, then a drop (#1029 1027-5) ──

    /** A Sleep written and not reported yet, the widget's Wake, then the drop. */
    private fun wakeOverALostSleep() {
        ask(WindowReason.WidgetSleep)
        link(true)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        ask(WindowReason.WidgetWake)
        link(false)
    }

    @Test
    fun a_wake_over_a_lost_sleep_waits_a_wakes_connect_time() {
        wakeOverALostSleep()
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
        assertEquals(false, window.asking?.sleep)
        port.clock += HeadlessWindow.SLEEP_CONFIRM_MS + 1
        window.check()
        assertTrue(window.live, "not the Sleep's minute")
        port.clock += HeadlessWindow.CONNECT_TIMEOUT_MS - HeadlessWindow.SLEEP_CONFIRM_MS - 2
        window.check()
        assertTrue(window.live)
        port.clock += 1
        window.check()
        assertNull(window.phase)
        assertFalse((port.notices.single() as WindowNotice.Unreachable).sleep, "couldn't reach it to wake it")
    }

    @Test
    fun a_wake_over_a_lost_sleep_goes_out_on_the_next_link() {
        wakeOverALostSleep()
        port.clock += 5 * MIN
        window.check()
        link(true)
        report(asleep = true)
        assertEquals(listOf("sleep", "wake"), port.writes)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        assertTrue(port.notices.isEmpty())
    }

    /** A flapping link doesn't stretch it: the time runs from the ask. */
    @Test
    fun drops_do_not_stretch_the_connect_time() {
        wakeOverALostSleep()
        repeat(9) {
            port.clock += MIN
            port.linkReady = true
            window.onLink(true)
            port.linkReady = false
            window.onLink(false)
        }
        assertTrue(window.live)
        port.clock += MIN
        window.check()
        assertNull(window.phase)
    }

    /** With the link up and the Sleep never reported, the minute stands, and the Wake's failure is said. */
    @Test
    fun a_wake_behind_a_sleep_never_reported_says_it_failed() {
        ask(WindowReason.WidgetSleep)
        link(true)
        report(asleep = false)
        ask(WindowReason.WidgetWake)
        port.clock += HeadlessWindow.SLEEP_CONFIRM_MS
        window.check()
        assertNull(window.phase)
        assertTrue(port.notices.single() is WindowNotice.CouldNotWake)
    }

    /** What the widget shows as on its way (#824). */
    @Test
    fun asking_is_the_newest_ask_until_the_de1_answers() {
        assertNull(window.asking)
        startWake()
        assertEquals(false, window.asking?.sleep)
        link(true)
        report(asleep = true)
        assertEquals(false, window.asking?.sleep)
        report(asleep = false)
        assertNull(window.asking, "awake")
        ask(WindowReason.WidgetSleep)
        assertEquals(true, window.asking?.sleep)
        report(asleep = true)
        assertNull(window.asking)
    }

    // ── The last ask wins, in the core (#968, #1027 review) ────────────

    /** #968 item 1: widget Wake, then widget Sleep before the link is
     *  READY: the core holds the Sleep, which superseded the wake, so no
     *  wake ever goes out. */
    @Test
    fun a_sleep_before_the_link_turns_a_wake_window_around() {
        for (asleepAlready in listOf(false, true)) {
            val port = FakePort()
            val window = HeadlessWindow(port)
            window.start(WindowReason.WidgetWake, builtSession = true, appInFront = false)
            val wake = port.intentId!!
            window.start(WindowReason.WidgetSleep, builtSession = true, appInFront = false)
            assertEquals(PowerStatus.Ended(PowerEnd.Superseded), port.statusOf(wake))
            assertEquals("Putting your DE1 to sleep", port.view?.title)
            port.link(true)
            window.onLink(true)
            port.report(asleepAlready)
            window.onMachineState(asleepAlready)
            assertFalse("wake" in port.writes, "never woken against the last ask")
            if (asleepAlready) {
                assertNull(window.phase)
                assertTrue(port.writes.isEmpty())
            } else {
                assertEquals(listOf("sleep"), port.writes)
                assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
                port.report(true)
                window.onMachineState(true)
                assertNull(window.phase)
            }
            assertTrue(port.notices.isEmpty())
        }
    }

    /** #968 item 2: a Sleep while the wake is in flight waits in the core for
     *  the wake's report, and goes out once the DE1 reports awake. */
    @Test
    fun a_sleep_while_the_wake_is_in_flight_goes_out_once_awake() {
        startWake()
        link(true)
        report(asleep = true)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        ask(WindowReason.WidgetSleep)
        assertEquals(listOf("wake"), port.writes, "nothing before the wake's report")
        report(asleep = false)
        assertEquals(listOf("wake", "sleep"), port.writes)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        report(asleep = true)
        assertNull(window.phase)
    }

    /** #1027 review 3: that Sleep is bound to its link. The link dropping
     *  drops it; the window carries on for its wake, and the reconnect
     *  finding the DE1 awake sends no Sleep. */
    @Test
    fun a_sleep_asked_mid_wake_dies_with_its_link() {
        startWake()
        link(true)
        report(asleep = true)
        ask(WindowReason.WidgetSleep)
        link(false)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        link(true)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        window.check()
        assertEquals(listOf("wake"), port.writes)
    }

    /** A Sleep on a wake that never lands: the DE1 stayed asleep, as last
     *  asked, so the window ends without "couldn't wake". */
    @Test
    fun a_sleep_on_a_wake_that_never_lands_ends_quietly() {
        startWake()
        link(true)
        report(asleep = true)
        ask(WindowReason.WidgetSleep)
        port.clock += HeadlessWindow.WAKING_TIMEOUT_MS
        window.check()
        assertNull(window.phase)
        assertEquals(listOf("wake"), port.writes)
        assertTrue(port.notices.isEmpty())
    }

    /** Wake again after the Sleep: the newer ask supersedes it, the DE1
     *  stays awake. */
    @Test
    fun a_wake_asked_after_the_sleep_supersedes_it() {
        startWake()
        link(true)
        report(asleep = true)
        ask(WindowReason.WidgetSleep)
        ask(WindowReason.WidgetWake)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        window.check()
        assertEquals(listOf("wake"), port.writes)
    }

    /** The same the other way: Sleep, then Wake before the link is READY. */
    @Test
    fun a_wake_before_the_link_turns_a_sleep_window_around() {
        ask(WindowReason.WidgetSleep)
        ask(WindowReason.WidgetWake)
        link(true)
        report(asleep = true)
        assertEquals(listOf("wake"), port.writes)
        assertEquals(listOf(true), port.wakes)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
    }

    /** Sleep written, then Wake: the core waits for the Sleep's report, then
     *  wakes the DE1 once, and the window carries on as a wake window. */
    @Test
    fun a_wake_while_the_sleep_is_in_flight_goes_out_once_asleep() {
        ask(WindowReason.WidgetSleep)
        link(true)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        ask(WindowReason.WidgetWake)
        assertEquals(listOf("sleep"), port.writes)
        report(asleep = true)
        assertEquals(listOf("sleep", "wake"), port.writes)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
    }

    /** #1029 (1027b-10): Keep awake as the idle timer's Sleep is landing.
     *  The Sleep's report doesn't end the window: the core wakes the DE1
     *  again and the window follows it. [late]: the core had that report, and
     *  sent the wake, before the window heard it. */
    @Test
    fun keep_awake_as_the_idle_sleep_lands_wakes_the_de1_again() {
        for (late in listOf(false, true)) {
            val port = FakePort()
            val window = HeadlessWindow(port)
            fun report(asleep: Boolean) {
                port.report(asleep)
                window.onMachineState(asleep)
            }
            window.start(WindowReason.WidgetWake, builtSession = true, appInFront = false)
            port.link(true)
            window.onLink(true)
            report(true)
            report(false)
            port.idleSleep()
            if (late) port.report(true)
            window.keepAwake(window.windowId)
            if (late) window.onMachineState(true) else report(true)
            assertEquals(listOf("wake", "sleep", "wake"), port.writes, "late=$late")
            assertEquals(HeadlessWindow.Phase.Waking, window.phase, "late=$late")
            assertEquals(0, port.calls.count { it == "endSession" }, "late=$late")
            report(false)
            assertEquals(HeadlessWindow.Phase.Awake, window.phase, "late=$late")
            // Answered: the next Sleep ends the window as before.
            port.idleSleep()
            report(true)
            assertNull(window.phase, "late=$late")
            assertEquals(1, port.calls.count { it == "endSession" }, "late=$late")
        }
    }

    /** The same with the core holding the wake back for now (a write it
     *  waits for): the window waits with it. */
    @Test
    fun keep_awake_held_back_as_the_idle_sleep_lands_keeps_the_window() {
        awake()
        port.idleSleep()
        window.keepAwake(window.windowId)
        port.fence = HeadlessOutcome.NOT_READY
        report(asleep = true)
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
        port.fence = null
        // The core's next tick sends it.
        port.report(true)
        window.check()
        assertEquals(listOf("wake", "sleep", "wake"), port.writes)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
    }

    /** A scheduled Sleep supersedes a Keep awake not sent yet, the DE1
     *  already asleep: the Sleep's report is past, so the window ends here
     *  rather than wait for another until its ceiling. */
    @Test
    fun a_scheduled_sleep_over_a_waiting_keep_awake_ends_the_window() {
        awake()
        port.idleSleep()
        window.keepAwake(window.windowId)
        port.fence = HeadlessOutcome.NOT_READY
        report(asleep = true)
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
        port.scheduledSleep()
        window.check()
        assertNull(window.phase)
        assertNull(port.backstop)
        assertEquals(1, port.calls.count { it == "endSession" })
        assertEquals(listOf("wake", "sleep"), port.writes)
    }

    /** The same with Keep awake's wake already out: the window sees the DE1
     *  wake and the scheduled Sleep land, then ends. */
    @Test
    fun a_scheduled_sleep_over_a_sent_keep_awake_is_seen_through() {
        awake()
        port.idleSleep()
        window.keepAwake(window.windowId)
        report(asleep = true)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        port.scheduledSleep()
        window.check()
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
        report(asleep = false)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        report(asleep = true)
        assertNull(window.phase)
        assertEquals(listOf("wake", "sleep", "wake", "sleep"), port.writes)
    }

    /** Keep awake's wake went out, then Sleep now, all before the window
     *  heard the idle Sleep's report: the Sleep still goes out once the wake
     *  lands. */
    @Test
    fun a_sleep_now_behind_keep_awakes_wake_still_goes_out() {
        awake()
        port.idleSleep()
        port.report(true)
        window.keepAwake(window.windowId)
        window.sleepNow(window.windowId)
        window.onMachineState(true)
        report(asleep = false)
        assertEquals(listOf("wake", "sleep", "wake", "sleep"), port.writes)
        report(asleep = true)
        assertNull(window.phase)
    }

    /** Sleep now the core can't take yet (a profile upload's guard) waits in
     *  the core and goes out on the window's next admission, never asked
     *  again. */
    @Test
    fun sleep_now_waiting_goes_out_when_admitted() {
        awake()
        port.fence = HeadlessOutcome.NOT_READY
        window.sleepNow(window.windowId)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
        port.fence = null
        window.check()
        assertEquals(1, port.sleeps, "one ask")
        assertEquals(listOf("wake", "sleep"), port.writes)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
    }

    /** #1027 review 2: Keep awake supersedes a Sleep now still waiting; the
     *  guard clearing sends nothing. */
    @Test
    fun keep_awake_supersedes_a_waiting_sleep_now() {
        awake()
        port.fence = HeadlessOutcome.NOT_READY
        window.sleepNow(window.windowId)
        val sleep = port.intentId!!
        window.keepAwake(window.windowId)
        assertEquals(PowerStatus.Ended(PowerEnd.Superseded), port.statusOf(sleep))
        port.fence = null
        window.check()
        assertEquals(listOf("wake"), port.writes)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase)
    }

    /** #1027 review 3: a waiting Sleep now is dropped by Crema opening, or
     *  by its link dropping: nothing goes out on the reconnect. */
    @Test
    fun a_waiting_sleep_now_dies_with_presence_or_its_link() {
        for (byLink in listOf(false, true)) {
            val port = FakePort()
            val window = HeadlessWindow(port)
            window.start(WindowReason.WidgetWake, builtSession = true, appInFront = false)
            port.link(true)
            window.onLink(true)
            port.report(true)
            window.onMachineState(true)
            port.report(false)
            window.onMachineState(false)
            port.fence = HeadlessOutcome.NOT_READY
            window.sleepNow(window.windowId)
            if (byLink) {
                port.link(false)
                window.onLink(false)
                port.link(true)
                window.onLink(true)
                port.fence = null
                port.report(false)
                window.onMachineState(false)
            } else {
                port.attend()
                window.onAppForeground()
                port.fence = null
                window.check()
            }
            assertEquals(listOf("wake"), port.writes, "byLink=$byLink")
            assertEquals(HeadlessWindow.Phase.Awake, window.phase, "byLink=$byLink")
        }
    }

    /** A Sleep on a scheduled wake's window: a sleep window now (the core's
     *  ask superseded the schedule's wake). A second scheduled alarm is not a
     *  user's ask. */
    @Test
    fun a_sleep_on_a_scheduled_wake_window_before_the_wake() {
        startWake(WindowReason.ScheduledWake(ticket(0L)))
        ask(WindowReason.ScheduledWake(ticket(0L)))
        assertEquals(listOf(0L), port.scheduleAsks)
        assertEquals(HeadlessWindow.Phase.Connecting, window.phase)
        ask(WindowReason.WidgetSleep)
        link(true)
        report(asleep = false)
        assertEquals(listOf("sleep"), port.writes)
        assertEquals(HeadlessWindow.Phase.Sleeping, window.phase)
        assertTrue(port.wakes.isEmpty())
    }

    /** #1027 review 7: the user's Wake on a scheduled window is the user's
     *  ask, which the core sends whatever became of the schedule's. */
    @Test
    fun a_users_wake_on_a_scheduled_window_is_sent() {
        startWake(WindowReason.ScheduledWake(ticket(0L)))
        ask(WindowReason.WidgetWake)
        link(true)
        report(asleep = true)
        assertEquals(listOf("wake"), port.writes)
        assertEquals(HeadlessWindow.Phase.Waking, window.phase)
    }

    /** #1027 review 6: the latest ask is the window's, with its own
     *  authority: a widget Sleep after a notification's goes out unbound,
     *  and a notification's after a widget's carries its receipt. */
    @Test
    fun the_latest_sleep_ask_carries_its_own_authority() {
        for (notificationLast in listOf(false, true)) {
            val port = FakePort()
            val window = HeadlessWindow(port)
            val binding = receipt()
            val first = if (notificationLast) WindowReason.WidgetSleep else WindowReason.NotificationAction(binding)
            val last = if (notificationLast) WindowReason.NotificationAction(binding) else WindowReason.WidgetSleep
            window.start(first, builtSession = true, appInFront = false)
            window.start(last, builtSession = true, appInFront = false)
            port.link(true)
            window.onLink(true)
            port.report(false)
            window.onMachineState(false)
            assertEquals(listOf("sleep"), port.writes)
            assertEquals(if (notificationLast) binding else null, port.admitReceipts.last())
        }
    }

    /** #1027 review 9: no ask stands past the outer bound, and the bound is
     *  checked before any admission: a Sleep now that becomes writable as it
     *  passes is never written. */
    @Test
    fun nothing_is_admitted_past_the_outer_bound() {
        val started = port.clock
        awake()
        port.clock = started + HeadlessWindow.WINDOW_MAX_MS - 30_000
        port.due = port.clock + 30 * MIN // a countdown pinned past the bound
        port.fence = HeadlessOutcome.NOT_READY
        window.sleepNow(window.windowId)
        assertEquals(HeadlessWindow.Phase.Awake, window.phase, "Sleep now waits")
        assertEquals(started + HeadlessWindow.WINDOW_MAX_MS, port.untils.last())
        port.clock = started + HeadlessWindow.WINDOW_MAX_MS
        port.fence = null
        window.check()
        assertNull(window.phase)
        assertEquals(listOf("wake"), port.writes)
    }

    /** #968 item 4: a countdown pinned for hours (use, an error state) moves
     *  the ceiling on forever; the outer bound ends the window anyway, with
     *  "still awake", and never writes Sleep. */
    @Test
    fun the_outer_bound_ends_a_window_whatever_the_countdown_does() {
        val started = port.clock
        awake()
        while (window.live && port.clock < started + HeadlessWindow.WINDOW_MAX_MS + 60 * MIN) {
            port.due = port.clock + 30 * MIN
            port.clock += MIN
            window.check()
            assertTrue(port.backstop == null || port.backstop!!.second <= started + HeadlessWindow.WINDOW_MAX_MS)
        }
        assertEquals(started + HeadlessWindow.WINDOW_MAX_MS, port.clock)
        assertEquals(listOf<WindowNotice>(WindowNotice.StillAwake), port.notices)
        assertEquals(0, port.sleeps)
        assertEquals("endSession", port.calls.last())
    }

    private companion object {
        const val MIN = 60_000L
    }
}
