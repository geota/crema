package coffee.crema.ui.components

import coffee.crema.core.KeepAwakeMode
import coffee.crema.core.KeepScreenAwake
import kotlin.test.Test
import kotlin.test.assertEquals

/** The "Keep screen awake" hint (X41, amended 2026-12-09): what Crema does,
 *  then what happens after it lets go. */
class KeepAwakeHintTest {
    private fun choice(mode: KeepAwakeMode, minutes: Int = 10) = KeepScreenAwake(mode, minutes.toUInt())

    @Test
    fun `names the device timeout after release when readable`() {
        assertEquals(
            "Crema keeps the screen on until the screensaver starts. Then the screen turns off after one more device timeout (2 min).",
            keepAwakeHint(choice(KeepAwakeMode.UntilSaver), 30, 120_000),
        )
        assertEquals(
            "Crema keeps the screen on for 10 min after you last use it. Then the screen turns off after one more device timeout (30 s).",
            keepAwakeHint(choice(KeepAwakeMode.Minutes), 0, 30_000),
        )
        assertEquals(
            "Crema doesn't keep the screen on. The screen turns off after the device timeout.",
            keepAwakeHint(choice(KeepAwakeMode.Device), 30, null),
        )
        assertEquals("Crema keeps the screen on while it's open.", keepAwakeHint(choice(KeepAwakeMode.Always), 30, 60_000))
    }

    @Test
    fun `a timed hold reads as the saver's time when the saver is later`() {
        assertEquals(
            "Crema keeps the screen on for 30 min after you last use it. Then the screen turns off after one more device timeout.",
            keepAwakeHint(choice(KeepAwakeMode.Minutes, 5), 30, null),
        )
        assertEquals(30, keepAwakeEffectiveMinutes(choice(KeepAwakeMode.Minutes, 5), 30))
        assertEquals(45, keepAwakeEffectiveMinutes(choice(KeepAwakeMode.Minutes, 45), 30))
        assertEquals(1, keepAwakeEffectiveMinutes(choice(KeepAwakeMode.Minutes, 0), 0))
    }

    @Test
    fun `no saver and a device timeout of Never say so`() {
        assertEquals(
            "No screensaver is set, so Crema doesn't keep the screen on. The screen turns off after the device timeout (1 min).",
            keepAwakeHint(choice(KeepAwakeMode.UntilSaver), 0, 60_000),
        )
        assertEquals(
            "Crema keeps the screen on until the screensaver starts. Your device's screen timeout is Never, so the screen then stays on.",
            keepAwakeHint(choice(KeepAwakeMode.UntilSaver), 30, Int.MAX_VALUE.toLong()),
        )
        assertEquals(null, deviceTimeoutLabel(Int.MAX_VALUE.toLong()))
        assertEquals("1 h", deviceTimeoutLabel(3_600_000))
    }
}
