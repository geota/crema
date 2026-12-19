package coffee.crema.ui

import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import coffee.crema.core.WeightChipShows
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** Brew's one weight chip (#665, the owner's Option A): the core picks the
 *  scale (`weight_chip`, its own vectors); these are the shell's words for
 *  each of its answers, as in `brew-chip-options.html`. */
class WeightChipTest {

    private fun input(
        shows: WeightChipShows?,
        status: DoseFollowStatus? = DoseFollowStatus.Waiting,
        doseG: Float? = null,
        liveG: Float? = 14.2f,
        at: Long? = null,
        noTare: Boolean = false,
    ) = WeightChipInput(
        shows = shows,
        doseFollow = status?.let { DoseFollowView(status = it, doseG = doseG, liveG = liveG, scaleName = "Skale II", capturedAtMs = at) },
        doseLiveG = liveG,
        doseName = "Skale II",
        cupLiveG = 24.6f,
        yieldG = 40f,
        clock = { "7:38" },
        noTare = noTare,
    )

    @Test
    fun `a container on the dose scale needs no tare`() {
        assertEquals("Skale II · no tare needed", weightChip(input(WeightChipShows.Dose, DoseFollowStatus.Waiting, noTare = true)).sub)
        assertEquals("Skale II · weighing… · no tare needed", weightChip(input(WeightChipShows.Dose, DoseFollowStatus.Weighing, noTare = true)).sub)
    }

    @Test
    fun `Scale, and no answer yet, are today's Weight tile`() {
        val today = WeightChip(ChipScale.CUP, "Weight", 24.6f, null, null)
        assertEquals(today, weightChip(input(WeightChipShows.Scale)))
        assertEquals(today, weightChip(input(null)))
    }

    @Test
    fun `Dose, weighing then weighed`() {
        val weighing = weightChip(input(WeightChipShows.Dose, DoseFollowStatus.Weighing))
        assertEquals(ChipScale.DOSE, weighing.scale)
        assertEquals("Dose", weighing.label)
        assertEquals(14.2f, weighing.valueG)
        assertEquals("Skale II · weighing…", weighing.sub)
        assertEquals("weighing…", weighing.phoneSub)
        assertFalse(weighing.weighed)

        val weighed = weightChip(input(WeightChipShows.Dose, DoseFollowStatus.Captured, doseG = 18.1f, liveG = 18.2f, at = 1L))
        assertEquals(18.1f, weighed.valueG, "the weighed dose, not the live weight")
        assertTrue(weighed.weighed)
        assertEquals("Skale II · 7:38 · 1:2.2", weighed.sub)
        assertEquals("weighed 7:38", weighed.phoneSub)

        assertEquals("Skale II · following paused", weightChip(input(WeightChipShows.Dose, DoseFollowStatus.Paused)).sub)
        assertEquals("Skale II · used · weigh again", weightChip(input(WeightChipShows.Dose, DoseFollowStatus.Used)).sub)
        assertEquals("Skale II · tare, then weigh", weightChip(input(WeightChipShows.Dose, DoseFollowStatus.Waiting)).sub)
    }

    @Test
    fun `the cup during the shot, its result after, and the dose scale gone`() {
        assertEquals(WeightChip(ChipScale.CUP, "Cup", 24.6f, "↻ now the cup", "↻ now the cup"), weightChip(input(WeightChipShows.Cup)))
        assertEquals(WeightChip(ChipScale.CUP, "Cup", 24.6f, "shot · then the dose", "shot done"), weightChip(input(WeightChipShows.CupAfterShot)))
        assertEquals(WeightChip(ChipScale.CUP, "Cup", 24.6f, "dose scale gone", "dose scale gone"), weightChip(input(WeightChipShows.DoseGone, DoseFollowStatus.Stale)))
    }
}
