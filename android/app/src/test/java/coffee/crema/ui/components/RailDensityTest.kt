package coffee.crema.ui.components

import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * Pins the rail's compact/regular switch (issue 06) with the two pips every
 * rail has: a phone in landscape goes compact so all six destinations and both
 * pips fit; a 7" tablet in landscape (≈576dp under its status bar) and taller
 * keep the labelled rail.
 */
class RailDensityTest {
    private fun density(heightDp: Float) = railLayout(heightDp, pips = 2).density

    @Test
    fun `phone landscape heights are compact`() {
        for (h in listOf(320f, 360f, 426f)) assertEquals(RailDensity.Compact, density(h), "$h")
    }

    @Test
    fun `tablet landscape heights stay regular`() {
        for (h in listOf(576f, 600f, 800f)) assertEquals(RailDensity.Regular, density(h), "$h")
    }
}
