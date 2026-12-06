package coffee.crema.ui

import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** Brew's one weight chip (#665, the owner's Option A), state by state as
 *  in `brew-chip-options.html`. */
class WeightChipTest {

    private fun input(
        status: DoseFollowStatus? = DoseFollowStatus.Waiting,
        ready: Boolean = true,
        remembered: Boolean = true,
        shot: Boolean = false,
        after: Boolean = false,
        recipe: Boolean = false,
        doseG: Float? = null,
        liveG: Float? = 14.2f,
        at: Long? = null,
    ) = WeightChipInput(
        doseScaleReady = ready,
        doseScaleRemembered = remembered,
        doseFollow = status?.let { DoseFollowView(status = it, doseG = doseG, liveG = liveG, scaleName = "Skale II", capturedAtMs = at) },
        doseLiveG = liveG,
        doseName = "Skale II",
        cupLiveG = 24.6f,
        shotRunning = shot,
        afterShot = after,
        recipeRunning = recipe,
        yieldG = 40f,
        clock = { "7:38" },
    )

    @Test
    fun `one scale is today's Weight tile`() {
        val c = weightChip(input(status = DoseFollowStatus.Off, ready = false, remembered = false))
        assertEquals(WeightChip(ChipScale.CUP, "Weight", 24.6f, null, null), c)
    }

    @Test
    fun `idle, the dose scale weighing, then weighed`() {
        val weighing = weightChip(input(status = DoseFollowStatus.Weighing))
        assertEquals(ChipScale.DOSE, weighing.scale)
        assertEquals("Dose", weighing.label)
        assertEquals(14.2f, weighing.valueG)
        assertEquals("Skale II · weighing…", weighing.sub)
        assertEquals("weighing…", weighing.phoneSub)
        assertFalse(weighing.weighed)

        val weighed = weightChip(input(status = DoseFollowStatus.Captured, doseG = 18.1f, liveG = 18.2f, at = 1L))
        assertEquals(18.1f, weighed.valueG, "the weighed dose, not the live weight")
        assertTrue(weighed.weighed)
        assertEquals("Skale II · 7:38 · 1:2.2", weighed.sub)
        assertEquals("weighed 7:38", weighed.phoneSub)
    }

    @Test
    fun `during the shot the cup, then its result until the cup comes off`() {
        val shot = weightChip(input(status = DoseFollowStatus.Held, shot = true))
        assertEquals(WeightChip(ChipScale.CUP, "Cup", 24.6f, "↻ now the cup", "↻ now the cup"), shot)
        val after = weightChip(input(status = DoseFollowStatus.Used, after = true))
        assertEquals(WeightChip(ChipScale.CUP, "Cup", 24.6f, "shot · then the dose", "shot done"), after)
        assertEquals(ChipScale.DOSE, weightChip(input(status = DoseFollowStatus.Used)).scale, "then the dose again")
    }

    @Test
    fun `a recipe run stays on the cup scale`() {
        assertEquals("Weight", weightChip(input(status = DoseFollowStatus.Captured, doseG = 18f, recipe = true)).label)
    }

    @Test
    fun `the dose scale gone shows the cup and says so, but not before it first connects`() {
        val gone = weightChip(input(status = DoseFollowStatus.Stale, ready = false))
        assertEquals(WeightChip(ChipScale.CUP, "Cup", 24.6f, "dose scale gone", "dose scale gone"), gone)
        val connecting = weightChip(input(status = DoseFollowStatus.Off, ready = false))
        assertEquals("Weight", connecting.label)
        assertEquals(null, connecting.sub)
    }

    @Test
    fun `the shot's result holds until the cup comes off or 30 s`() {
        val p = WeightChipPhase()
        assertFalse(p.afterShot(false, 0f, 0), "no shot yet")
        assertFalse(p.afterShot(true, 20f, 1_000), "running")
        assertTrue(p.afterShot(false, 39.6f, 2_000), "ended: the result")
        assertTrue(p.afterShot(false, 39.6f, 20_000))
        assertFalse(p.afterShot(false, -112f, 21_000), "the cup came off")
        assertFalse(p.afterShot(false, 39.6f, 22_000), "and stays off until the next shot")

        val q = WeightChipPhase()
        q.afterShot(true, 20f, 0)
        assertTrue(q.afterShot(false, 39.6f, 1_000))
        assertTrue(q.afterShot(false, 39.6f, 30_999))
        assertFalse(q.afterShot(false, 39.6f, 31_000), "30 s after the end")
    }
}
