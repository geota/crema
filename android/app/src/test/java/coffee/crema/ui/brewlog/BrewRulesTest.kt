package coffee.crema.ui.brewlog

import coffee.crema.core.Bean
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.toCommonSettings
import coffee.crema.settings.withCommonSettings
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BrewRulesTest {
    @Test fun unsetCuesReadTheCoreDefaultsAndExplicitChoicesWin() {
        // The default values themselves are the core's (pinned by core tests).
        var asked = 0
        val coreSound = { asked++; false }
        val coreHaptics = { asked++; true }
        assertFalse(BrewCueDefaults.soundOn(null, coreSound))
        assertTrue(BrewCueDefaults.hapticsOn(null, coreHaptics))
        assertEquals(2, asked)
        assertTrue(BrewCueDefaults.soundOn(true, coreSound))
        assertFalse(BrewCueDefaults.hapticsOn(false, coreHaptics))
        assertEquals(2, asked) // an explicit choice never asks the core
    }

    @Test fun untouchedCueSettingsStayUnsetThroughCommonSettings() {
        // A user who never toggled keeps null (→ today's defaults) across a
        // persist / restore round-trip; an explicit choice survives as-is.
        val fresh = AppPrefs()
        assertNull(fresh.toCommonSettings().brewCueSound)
        assertNull(fresh.toCommonSettings().brewCueHaptics)
        assertNull(AppPrefs().withCommonSettings(fresh.toCommonSettings()).brewCueSound)
        val chosen = AppPrefs(brewCueSound = true, brewCueHaptics = false)
        val back = AppPrefs().withCommonSettings(chosen.toCommonSettings())
        assertEquals(true, back.brewCueSound)
        assertEquals(false, back.brewCueHaptics)
    }

    private fun bag(remaining: Float?) =
        Bean(id = "b", name = "b", metadata = kotlinx.serialization.json.JsonNull, createdAt = 0L, updatedAt = 0L, remaining = remaining)

    @Test fun overdrawWarnsOnlyWhenTheDoseExceedsWhatIsLeft() {
        assertTrue(BrewBeanRules.overdraws(bag(12f), 15.0))
        assertFalse(BrewBeanRules.overdraws(bag(12f), 12.0))
        assertFalse(BrewBeanRules.overdraws(bag(0f), 15.0)) // nothing recorded
        assertFalse(BrewBeanRules.overdraws(bag(null), 15.0))
        assertFalse(BrewBeanRules.overdraws(null, 15.0))
        assertEquals(
            "More than the 12 g left in this bag — saving floors the bag at zero.",
            BrewBeanRules.overdrawNote(bag(12f)),
        )
    }
}
