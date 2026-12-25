package coffee.crema.machine

import coffee.crema.ui.CoreBounds
import coffee.crema.ui.QcBounds
import coffee.crema.ui.QcSteam
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

/**
 * F8: the Quick Controls, relay and editor ranges come from the core's one
 * bounds table (host build of the core). The values are pinned by the core
 * tests; these check Android reads them and refuses what the steppers can't
 * produce.
 */
class CoreBoundsTest {
    @Test
    fun `QcField and AdjustCup ranges come from the core table`() {
        val q = CoreBounds.qc
        assertEquals(q.flushTimeS.min.toDouble(), QcBounds.FLUSH_TIME_MIN_S)
        assertEquals(q.steamTempC.max.toDouble(), QcSteam.MAX_TEMP_C)
        assertEquals(q.doseG.max.toDouble(), QcBounds.DOSE_MAX_G)

        // Flush time starts at 1 s (decided); 0 is now refused on the relay.
        assertNotNull(QcField.FLUSH_TIME.refusal(0f))
        assertNull(QcField.FLUSH_TIME.refusal(1f))
        assertNotNull(QcField.STEAM_FLOW.refusal(3.1f))
        assertNull(QcField.STEAM_TEMP.refusal(0f), "steam off is always allowed")
        assertNotNull(QcField.STEAM_TEMP.refusal(120f))

        fun brew(dose: Double, yieldOut: Double) =
            MachineCommand.AdjustCup(coffee.crema.core.CupChanges(dose = dose.toFloat(), yield = yieldOut.toFloat(), brewTemp = 93f)).refusal()
        assertNull(brew(30.0, 36.0))
        assertNotNull(brew(31.0, 36.0), "dose above the stepper")
        assertNull(brew(30.0, 150.0), "the ratio stepper reaches 30 g × 5")
        assertNull(brew(15.0, 254.5), "a step from a filter's 255 g (X15)")
        assertNull(brew(15.0, 2000.0))
        assertNotNull(brew(15.0, 2000.5), "past the editor's top")
        assertNull(brew(18.0, 0.0), "a yield of 0 means no weight target")
    }

    @Test
    fun `the editor table is the core's`() {
        val e = CoreBounds.editor
        assertEquals(listOf(100f, 12f, 12f, 2000f, 45f), listOf(e.segmentTempC.max, e.pressureBar.max, e.flowMlS.max, e.yieldG.max, e.tankTempC.max))
        assertEquals(60f, CoreBounds.brewDefaults.preinfuseS.max)
    }

    @Test
    fun `the recipe editors read the core's table (#1240)`() {
        val r = CoreBounds.recipe
        // Fields that reach the DE1 stop at the core's machine limits.
        assertEquals(listOf(5f, 30f), listOf(r.shotDoseG.min, r.shotDoseG.max))
        assertEquals(listOf(20f, 250f, 6f), listOf(r.waterG.min, r.waterG.max, r.waterTimesShot.max))
        assertEquals(listOf(135f, 170f, 1f), listOf(r.steamTempC.min, r.steamTempC.max, r.steamTempC.step))
        // No stepper range of their own left in the three editors.
        // A number, not a size in dp (`widthIn(max = 920.dp)`).
        val literal = Regex("""\b(?:min|max|step) = -?[0-9][0-9_]*(?:\.[0-9]+)?(?![0-9]|\.dp)""")
        for (name in listOf("RecipeStepSheet.kt", "SteamStepRows.kt", "RecipeDocEditor.kt")) {
            val src = java.io.File("src/main/java/coffee/crema/ui/recipes/$name").readText()
            assertEquals(emptyList(), literal.findAll(src).map { it.value }.toList(), name)
        }
    }
}
