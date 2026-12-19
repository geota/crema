package coffee.crema.beans

import coffee.crema.core.BagGrindSettingsEdit
import coffee.crema.core.BagGrindSettingsEditGrindRpmInner
import coffee.crema.core.BagGrindSettingsEditLiveInner
import coffee.crema.core.BagGrindSettingsEditPresetInner
import coffee.crema.core.GrinderPreset
import coffee.crema.core.GrinderSyncSettings
import coffee.crema.core.SettableRange
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The bag editor's grinder settings cross to the core (`bag_grind_settings`,
 * whose tests hold the rules), as on web: the shapes go both ways, and only
 * a model Crema can set has fields.
 */
class GrinderSettingsFieldsTest {
    private fun j(s: String): JsonElement = Json.parseToJsonElement(s)
    private val u = "u".repeat(32)
    private val espresso = GrinderPreset(uid = u, name = "Espresso", index = 2u, blade_gap = 300u, grind_rpm = 1200u, feed_rpm = 30u, total_grinds = 3)
    private val motto = "bookoo-motto-80"

    @Test
    fun theFieldsAndTheExportComeFromTheCore() {
        val v = bagGrindSettingsView(j("""{"grindRpm":1200,"preset":{"index":2,"uid":"$u"}}"""), listOf(espresso))
        assertEquals(1200u, v.grindRpm)
        assertEquals(u, v.selected)
        assertEquals(listOf("No preset", "Manual mode", "Espresso"), v.choices.map { it.label })
        assertEquals(2, bagGrindSettingsView(null, null).choices.size)
    }

    @Test
    fun anEditKeepsTheOtherKeysAndClamps() {
        val out = editBagGrindSettings(j("""{"burrTemp":1}"""), BagGrindSettingsEdit.GrindRpm(BagGrindSettingsEditGrindRpmInner("2000")), motto, null)
        assertTrue(out.changed)
        assertEquals(j("""{"burrTemp":1,"grindRpm":1500}"""), out.settings)
        val preset = editBagGrindSettings(null, BagGrindSettingsEdit.Preset(BagGrindSettingsEditPresetInner(u)), motto, listOf(espresso))
        assertEquals(j("""{"preset":{"index":2,"uid":"$u","name":"Espresso"}}"""), preset.settings)
        val live = editBagGrindSettings(null, BagGrindSettingsEdit.Live(BagGrindSettingsEditLiveInner(GrinderSyncSettings(feedRpm = 40u))), motto, null)
        assertEquals(j("""{"feedRpm":40}"""), live.settings)
        assertFalse(editBagGrindSettings(null, BagGrindSettingsEdit.GrindRpm(BagGrindSettingsEditGrindRpmInner("1200")), "niche-zero", null).changed)
    }

    @Test
    fun onlyAModelCremaCanSetHasFields() {
        val m = grinderSettable(motto)!!
        assertEquals(SettableRange(500u, 1500u), m.grindRpm)
        assertEquals(SettableRange(10u, 65u), m.feedRpm)
        assertEquals(10u.toUByte(), m.presets)
        assertNull(grinderSettable("niche-zero"))
        assertNull(grinderSettable(null))
    }
}
