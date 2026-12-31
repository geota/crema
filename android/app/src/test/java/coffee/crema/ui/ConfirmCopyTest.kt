package coffee.crema.ui

import coffee.crema.core.CalTarget
import coffee.crema.core.ConfirmQuestion
import coffee.crema.core.ConfirmText
import coffee.crema.core.DescaleBoiler
import coffee.crema.core.DescaleBoilerCoolingInner
import java.time.LocalDateTime
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** Android's side of the confirm words (X44): the core's table (`confirm_text`), through the bridge. Names are invented. */
class ConfirmCopyTest {
    private val zone = ZoneId.of("America/Los_Angeles")
    private fun at(y: Int, mo: Int, d: Int, h: Int, mi: Int) = LocalDateTime.of(y, mo, d, h, mi).atZone(zone).toInstant().toEpochMilli()

    @Test fun aShotIsNamedByDateAndTimeWithTheYearOnlyWhenItIsntThisOne() {
        val now = at(2026, 12, 10, 9, 0)
        assertEquals("Dec 6, 18:33", shotWhen(at(2026, 12, 6, 18, 33), now, zone))
        assertEquals("Jan 2, 2025, 07:05", shotWhen(at(2025, 1, 2, 7, 5), now, zone))
    }

    /** Each wrapper's values reach the core's words. */
    @Test fun aDeleteNamesItsObject() {
        assertEquals(
            ConfirmText(
                "Delete shot?",
                "“Placeholder Bloom” from Dec 6, 18:33 will be removed from this device and from Visualizer. It’s pinned. This can’t be undone.",
                "Delete",
            ),
            deleteShotText("Placeholder Bloom", "Dec 6, 18:33", pinned = true, remote = true),
        )
        assertEquals(
            "“Shot” will be removed from this device. This can’t be undone.",
            deleteShotText("Shot", null, pinned = false, remote = false).body,
        )
        assertEquals("“Synthetic Espresso” will be removed from this device. This can’t be undone.", deleteBagText("Synthetic Espresso", false).body)
    }

    @Test fun driveCopiesFollowTheListing() {
        assertEquals("Keep 1 automatic copy?", driveCopiesText(1, 2).title)
        assertEquals("Delete 2 copies", driveCopiesText(3, 2).confirmLabel)
        assertEquals("Delete older copies", driveCopiesText(3, null).confirmLabel)
    }

    @Test fun eachCycleHasItsOwnQuestion() {
        assertEquals(
            listOf("Start the descale cycle?", "Start the cleaning cycle?", "Start a steam rinse?"),
            listOf("descale", "clean", "steam-rinse").map { maintenanceText(it, DescaleBoiler.Cool, false).title },
        )
    }

    /** The steam boiler as the core last said it goes back with the question. */
    @Test fun aHotDescaleSaysHowLongToWait() {
        val hot = maintenanceText("descale", DescaleBoiler.Cooling(DescaleBoilerCoolingInner(45u)), fahrenheit = true)
        assertTrue("below 140 °F, in about 45 min." in hot.body, hot.body)
        assertEquals("Descale anyway", hot.confirmLabel)
        assertTrue("min." !in maintenanceText("descale", DescaleBoiler.Cooling(DescaleBoilerCoolingInner(null)), false).body)
        assertEquals("Start", maintenanceText("descale", DescaleBoiler.Unknown, false).confirmLabel)
    }

    @Test fun aQuestionWithAValueCrosses() {
        assertEquals("Set 230 V", confirmText(ConfirmQuestion.SetMainsVoltage(230u)).confirmLabel)
        assertEquals("Calibrate the pressure sensor?", confirmText(ConfirmQuestion.CalibrateSensor(CalTarget.Pressure)).title)
        assertEquals("Erase all data on this device?", confirmText(ConfirmQuestion.EraseAll).title)
    }

    @Test fun countsAreGroupedAsTheCoreGroupsThem() {
        assertEquals("1 bag", plural(1, "bag"))
        assertEquals("1,234 bags", plural(1234, "bag"))
    }
}
