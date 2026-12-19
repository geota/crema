package coffee.crema.ui

import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import kotlin.test.Test
import kotlin.test.assertEquals

/** The Dose stepper's badge, line and action (#665, DoseStates). */
class DoseStepperLineTest {

    private fun line(
        status: DoseFollowStatus,
        doseG: Float? = null,
        liveG: Float? = null,
        above: Boolean = false,
        at: Long? = null,
        usedAt: Long? = null,
        offer: Float? = null,
        cup: Boolean = true,
        remote: Boolean = false,
        vessel: String? = null,
    ) = doseStepperLine(
        view = DoseFollowView(status = status, doseG = doseG, liveG = liveG, scaleName = "Skale II", capturedAtMs = at, aboveRange = above, usedAtMs = usedAt, cupOfferG = offer),
        doseName = "Skale II",
        yieldG = 40f,
        cupScaleHere = cup,
        remote = remote,
        g = { "%.1f g".format(java.util.Locale.ROOT, it) },
        clock = { if (it == 1L) "7:38" else "7:41" },
        vesselLine = vessel,
    )

    @Test
    fun `a container on the dose scale needs no tare, and is named`() {
        val inCup = "in Example cup (42.6 g) · no tare needed"
        assertEquals(DoseStepperLine(null, "Skale II · $inCup"), line(DoseFollowStatus.Waiting, vessel = inCup))
        assertEquals(
            DoseStepperLine("Weighed", "Skale II · $inCup", DoseStepperAction.Pause),
            line(DoseFollowStatus.Captured, doseG = 18.1f, at = 1L, vessel = inCup),
        )
    }

    @Test
    fun `each state's line, as the design`() {
        assertEquals(DoseStepperLine(null, null), line(DoseFollowStatus.Off))
        assertEquals(DoseStepperLine(null, "Skale II · tare, then weigh"), line(DoseFollowStatus.Waiting))
        assertEquals(DoseStepperLine(null, "weighing… · 14.2 g · holds when steady"), line(DoseFollowStatus.Weighing, liveG = 14.2f))
        assertEquals(DoseStepperLine("Weighed", "Skale II · 7:38 · ratio 1:2.2", DoseStepperAction.Pause), line(DoseFollowStatus.Captured, doseG = 18.1f, at = 1L))
        assertEquals(DoseStepperLine(null, "142.6 g on the scale · tare with the cup on"), line(DoseFollowStatus.Waiting, liveG = 142.6f, above = true))
        assertEquals(DoseStepperLine("Typed", "the next steady weigh replaces it"), line(DoseFollowStatus.Typed, doseG = 18.5f))
        assertEquals(DoseStepperLine("Weighed", "next shot: 18.4 g weighed"), line(DoseFollowStatus.Held, doseG = 18.4f))
        assertEquals(DoseStepperLine(null, "used by the 7:41 shot · weigh again"), line(DoseFollowStatus.Used, doseG = 18.1f, usedAt = 2L))
        assertEquals(DoseStepperLine(null, "following paused for today", DoseStepperAction.Resume), line(DoseFollowStatus.Paused))
        assertEquals(DoseStepperLine(null, "Skale II disconnected · last weigh 7:38"), line(DoseFollowStatus.Stale, doseG = 18.1f, at = 1L))
    }

    @Test
    fun `one scale, the cup scale's steady weight is offered`() {
        assertEquals(
            DoseStepperLine(null, "cup scale reads a steady 18.3 g", DoseStepperAction.UseCupWeight("Use 18.3 g as dose")),
            line(DoseFollowStatus.Off, offer = 18.3f),
        )
    }

    @Test
    fun `the brew scale gone warns without moving the dose scale`() {
        assertEquals(
            DoseStepperLine("Weighed", "no brew scale: shot stops on time and volume"),
            line(DoseFollowStatus.Captured, doseG = 18.1f, at = 1L, cup = false),
        )
        // The dose scale gone too: just the dose scale's own line.
        assertEquals("Skale II disconnected · last weigh 7:38", line(DoseFollowStatus.Stale, at = 1L, cup = false).line)
    }

    @Test
    fun `a remote shows the hub's lines without the actions`() {
        assertEquals(DoseStepperLine("Weighed", "Skale II · 7:38 · ratio 1:2.2"), line(DoseFollowStatus.Captured, doseG = 18.1f, at = 1L, remote = true))
        assertEquals(DoseStepperLine(null, "cup scale reads a steady 18.3 g"), line(DoseFollowStatus.Off, offer = 18.3f, remote = true))
    }
}
