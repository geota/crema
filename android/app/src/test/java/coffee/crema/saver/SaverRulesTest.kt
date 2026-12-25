package coffee.crema.saver

import coffee.crema.core.MachineState
import coffee.crema.core.SaverBusyInput
import coffee.crema.core.SaverChange
import coffee.crema.core.SaverPresence
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * The saver's rules through the core's host build (#1088): the bridge
 * carries the shell's values the way the Kotlin copies read them. The rules
 * themselves are tested in `de1_domain::saver_presence`.
 */
class SaverRulesTest {
    private fun dims(minute: Int, idleMs: Long, start: Int = 22 * 60, end: Int = 6 * 60, nightOn: Boolean = true) =
        saverFrame(minute, epochMinute = 0, idleMs = idleMs, visibleMs = 0, nightOn = nightOn, nightStart = start, nightEnd = end).dimClock

    private fun frame(epochMinute: Long = 0, visibleMs: Long = 0) =
        saverFrame(0, epochMinute, idleMs = 0, visibleMs = visibleMs, nightOn = false, nightStart = 0, nightEnd = 0)

    @Test fun `night spans midnight and ends at six`() {
        assertFalse(dims(1260, 0))
        assertTrue(dims(1320, 0))
        assertTrue(dims(0, 0))
        assertTrue(dims(300, 0))
        assertFalse(dims(360, 0))
    }

    @Test fun `long idle is independent of night and measured from activity`() {
        assertFalse(dims(1380, 7_199_999, nightOn = false))
        assertTrue(dims(720, 7_200_000, nightOn = false))
        assertTrue(dims(720, 0, 11 * 60, 13 * 60))
        assertFalse(dims(780, 0, 11 * 60, 13 * 60))
        assertFalse(dims(720, -5_000, nightOn = false), "a touch since the last frame is no idle time")
    }

    @Test fun `opposite corners alternate every thirty minutes`() {
        assertFalse(frame(visibleMs = 1_799_999).swapCorner)
        assertTrue(frame(visibleMs = 1_800_000).swapCorner)
        assertFalse(frame(visibleMs = 3_600_000).swapCorner)
    }

    @Test fun `the drift and the row rotation step as before`() {
        for (minute in listOf(-3L, 0L, 1L, 29_000_000L, Long.MAX_VALUE / 100)) {
            val f = frame(epochMinute = minute)
            assertEquals((Math.floorMod(minute * 37, 25L) - 12).toInt(), f.driftX, "x at $minute")
            assertEquals((Math.floorMod(minute * 53, 25L) - 12).toInt(), f.driftY, "y at $minute")
        }
        assertEquals(2L, frame(visibleMs = 41_000).rotation)
    }

    @Test fun `busy states and holds keep the idle saver away`() {
        fun busy(state: MachineState? = null, flash: Boolean = false, shot: Boolean = false, upload: Boolean = false, run: Boolean = false) =
            saverBusy(SaverBusyInput(flashHolds = flash, shotRunning = shot, profileUploading = upload, runHoldsSaver = run, machineState = state))
        assertFalse(busy())
        assertFalse(busy(MachineState.Idle))
        assertFalse(busy(MachineState.Sleep))
        for (s in listOf(MachineState.Espresso, MachineState.Steam, MachineState.HotWater, MachineState.HotWaterRinse, MachineState.Descale, MachineState.Clean)) {
            assertTrue(busy(s), "$s")
        }
        assertTrue(busy(flash = true))
        assertTrue(busy(shot = true))
        assertTrue(busy(upload = true))
        assertTrue(busy(run = true))
    }

    @Test fun `the folder caps are the core's`() {
        assertEquals(500, folderPhotoCap)
        assertEquals(150L * 1024 * 1024, saverCacheBytes)
    }

    @Test fun `presence takes machine states by their names`() {
        val p = SaverPresence()
        fun report(prev: MachineState?, next: MachineState, now: Long, showing: Boolean = false): SaverChange {
            val change = p.machineState(prev?.string, next.string, now.toULong(), false, false, showing)
            return SaverChange.entries.first { it.string == change }
        }
        assertEquals(SaverChange.Keep, report(null, MachineState.Sleep, 1_000))
        p.idleSleepSent(2_000uL)
        assertEquals(SaverChange.Raise, report(MachineState.Idle, MachineState.GoingToSleep, 3_000))
        assertFalse(p.tapWakes(true, true, MachineState.GoingToSleep.string), "still going to sleep")
        assertEquals(SaverChange.Keep, report(MachineState.GoingToSleep, MachineState.Sleep, 4_000, showing = true))
        assertTrue(p.sleepIsIdleTimers())
        assertTrue(p.tapWakes(true, true, MachineState.Sleep.string))
        assertFalse(p.tapWakes(false, true, MachineState.Sleep.string), "the setting off")
        assertFalse(p.tapWakes(true, false, MachineState.Sleep.string), "no link")
        assertFalse(p.tapWakes(true, true, null))
        assertEquals(SaverChange.Dismiss, report(MachineState.Sleep, MachineState.Idle, 5_000, showing = true))
        p.appSleepRequested(6_000uL)
        assertEquals(SaverChange.Keep, report(MachineState.Idle, MachineState.Idle, 7_000), "an unrelated report keeps the mark")
        assertEquals(SaverChange.Keep, report(MachineState.Idle, MachineState.Sleep, 8_000), "the app's own sleep")
        assertFalse(p.sleepIsIdleTimers(), "and not the idle timer's")
    }
}
