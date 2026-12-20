package coffee.crema.ui

import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.BrewRecipe
import coffee.crema.core.ButtonAction
import coffee.crema.core.ButtonContext
import coffee.crema.core.ButtonMapEntry
import coffee.crema.core.CustomBrewMethod
import coffee.crema.settings.Setting
import coffee.crema.ui.brewlog.SaveMethodPrompt
import kotlin.reflect.full.memberProperties
import kotlin.reflect.full.primaryConstructor
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue

/**
 * #880: MainUiState's fields move into groups, one PR per group. A moved
 * field reads as before through its same-named getter, so every screen sees
 * the same value; and the constructor stays clear of the JVM's argument
 * limit that #879 hit.
 */
class MainUiStateGroupsTest {

    @Test
    fun `the cup scale's getters read its group`() {
        val g = CupScaleUi(
            state = ScaleBleManager.State.READY,
            buttonPill = null,
            buttonPress = ScaleButtonPress(1, 7),
            reconnecting = true,
            companion = true,
            capabilities = null,
            batteryPercent = 64,
            name = "BOOKOO_SC 502158",
            model = "Bookoo",
            firmware = "1.4.1",
            serial = "502158",
        )
        val ui = MainUiState(scales = ScalesUi(cupScale = g))
        assertEquals(g.state, ui.scaleState)
        assertEquals(g.buttonPill, ui.scaleButtonPill)
        assertEquals(g.buttonPress, ui.scaleButtonPress)
        assertEquals(g.reconnecting, ui.scaleReconnecting)
        assertEquals(g.companion, ui.scaleCompanion)
        assertEquals(g.capabilities, ui.scaleCapabilities)
        assertEquals(g.batteryPercent, ui.scaleBatteryPercent)
        assertEquals(g.name, ui.scaleName)
        assertEquals(g.model, ui.scaleModel)
        assertEquals(g.firmware, ui.scaleFirmware)
        assertEquals(g.serial, ui.scaleSerial)
        // The defaults are the old fields' defaults.
        val d = MainUiState()
        assertEquals(ScaleBleManager.State.IDLE, d.scaleState)
        assertEquals(false, d.scaleReconnecting)
        assertEquals(null, d.scaleName)
    }

    /** Every field of the scales group, read through [MainUiState]'s getter of
     *  the same name. */
    private fun scalesValues(ui: MainUiState): Map<String, Any?> {
        val getters = MainUiState::class.memberProperties.associateBy { it.name }
        return ScalesUi::class.primaryConstructor!!.parameters.associate { it.name!! to getters.getValue(it.name!!).get(ui) }
    }

    @Test
    fun `the scales getters keep the old flat values and defaults`() {
        // The old fields' defaults.
        val defaults = mapOf(
            "rememberedScaleAddress" to null, "rememberedScaleName" to null,
            "scaleButtons" to emptyList<ButtonMapEntry>(), "showButtonFeedback" to null,
            "scaleButtonsNudged" to emptyList<String>(), "scaleEchoed" to emptySet<Setting>(),
            "scaleVolume" to DEFAULT_SCALE_VOLUME, "scaleStandbyMinutes" to DEFAULT_SCALE_STANDBY_MINUTES,
            "cupScale" to CupScaleUi(), "doseScale" to DoseScaleUi(),
            "scaleFlowSmoothing" to false, "scaleAutoStop" to null,
            "scaleAutoStopFor" to emptyMap<Int, Int>(), "scaleAntiMistouch" to false, "scaleActiveMode" to null,
        )
        assertEquals(defaults, scalesValues(MainUiState()))

        val values = mapOf(
            "rememberedScaleAddress" to "AA:BB:CC:DD:EE:01", "rememberedScaleName" to "Example scale",
            "scaleButtons" to listOf(ButtonMapEntry(model = "Example", button = 1u, long = false, context = ButtonContext.Any, action = ButtonAction.Tare)),
            "showButtonFeedback" to false,
            "scaleButtonsNudged" to listOf("Example"), "scaleEchoed" to setOf(Setting.SCALE_VOLUME),
            "scaleVolume" to DEFAULT_SCALE_VOLUME + 1, "scaleStandbyMinutes" to DEFAULT_SCALE_STANDBY_MINUTES + 2,
            "cupScale" to CupScaleUi(name = "Example cup"), "doseScale" to DoseScaleUi(rememberedName = "Example dose"),
            "scaleFlowSmoothing" to true, "scaleAutoStop" to 1,
            "scaleAutoStopFor" to mapOf(2 to 1), "scaleAntiMistouch" to true, "scaleActiveMode" to 2,
        )
        val make = ScalesUi::class.primaryConstructor!!
        fun group(v: Map<String, Any?>) = make.callBy(make.parameters.associateWith { v.getValue(it.name!!) })
        val ui = MainUiState(scales = group(values), activeProfileId = "profile:example")
        assertEquals(values, scalesValues(ui))
        assertEquals(ui, ui.copy(scales = group(values)))
        // Each field on its own: only it changes, and the state is a new one.
        for ((field, default) in defaults) {
            val next = ui.copy(scales = group(values + (field to default)))
            assertEquals(values + (field to default), scalesValues(next), field)
            assertNotEquals(ui, next, field)
            assertEquals("profile:example", next.activeProfileId)
        }
    }

    private fun brewLibraryValues(ui: MainUiState): List<Any?> = listOf(
        ui.activeRecipeId, ui.lastBrewLogMethod, ui.brewRecipes, ui.lastRecipeByMethod,
        ui.builtinRecipes, ui.hiddenBuiltinRecipes, ui.customMethods, ui.saveMethodPrompt,
    )

    @Test
    fun `the brew library getters keep the old flat values and defaults`() {
        val recipe = BrewRecipe(
            id = "recipe:example", name = "Example brew", method = "pourover",
            doseG = 15f, waterG = 250f, createdAt = 1L, updatedAt = 2L,
        )
        val builtin = recipe.copy(id = "builtin:example", name = "Bundled example")
        val method = CustomBrewMethod(id = "custom:example", label = "Example", createdAt = 3L, updatedAt = 4L)
        val prompt = SaveMethodPrompt("shot:example", "Example", "example")
        val defaults = listOf(null, null, emptyList<BrewRecipe>(), emptyMap<String, String>(),
            emptyList<BrewRecipe>(), emptySet<String>(), emptyList<CustomBrewMethod>(), null)
        assertEquals(defaults, brewLibraryValues(MainUiState()))

        val g = BrewLibraryUi(
            activeRecipeId = recipe.id,
            lastBrewLogMethod = method.id,
            brewRecipes = listOf(recipe),
            lastRecipeByMethod = mapOf(recipe.method to recipe.id),
            builtinRecipes = listOf(builtin),
            hiddenBuiltinRecipes = setOf(builtin.id),
            customMethods = listOf(method),
            saveMethodPrompt = prompt,
        )
        val ui = MainUiState(brewLibrary = g, activeProfileId = "profile:example")
        val values = listOf<Any?>(recipe.id, method.id, listOf(recipe), mapOf(recipe.method to recipe.id),
            listOf(builtin), setOf(builtin.id), listOf(method), prompt)
        assertEquals(values, brewLibraryValues(ui))
        assertEquals(ui, ui.copy(brewLibrary = g.copy()))
        assertEquals(ui.hashCode(), ui.copy(brewLibrary = g.copy()).hashCode())

        // A field update is still just that field; both unrelated outer
        // fields and all the other library fields survive. Rebuild the old
        // flat list at each position to check both the getter and equality.
        val edits = listOf(
            g.copy(activeRecipeId = null) to null,
            g.copy(lastBrewLogMethod = null) to null,
            g.copy(brewRecipes = emptyList()) to emptyList<BrewRecipe>(),
            g.copy(lastRecipeByMethod = emptyMap()) to emptyMap<String, String>(),
            g.copy(builtinRecipes = emptyList()) to emptyList<BrewRecipe>(),
            g.copy(hiddenBuiltinRecipes = emptySet()) to emptySet<String>(),
            g.copy(customMethods = emptyList()) to emptyList<CustomBrewMethod>(),
            g.copy(saveMethodPrompt = null) to null,
        )
        for ((i, edit) in edits.withIndex()) {
            val (changed, value) = edit
            val next = ui.copy(brewLibrary = changed)
            assertEquals(values.toMutableList().apply { this[i] = value }, brewLibraryValues(next))
            assertNotEquals(ui, next)
            assertEquals("profile:example", next.activeProfileId)
            assertEquals(ui, next.copy(brewLibrary = g))
        }
        assertEquals(values, brewLibraryValues(ui.copy(activeProfileId = null)))
    }

    @Test
    fun `display idle settings read their group without changing defaults`() {
        val defaults = MainUiState()
        assertEquals(30, defaults.screensaverAfterMin)
        assertEquals(coffee.crema.core.KeepScreenAwake(coffee.crema.core.KeepAwakeMode.UntilSaver, 30u), defaults.keepScreenAwake)
        assertEquals(true, defaults.wakeMachineWithSaver)
        val ui = MainUiState(displayIdle = DisplayIdleUi(137, coffee.crema.core.KeepScreenAwake(coffee.crema.core.KeepAwakeMode.Minutes, 203u), false))
        assertEquals(137, ui.screensaverAfterMin)
        assertEquals(coffee.crema.core.KeepScreenAwake(coffee.crema.core.KeepAwakeMode.Minutes, 203u), ui.keepScreenAwake)
        assertEquals(false, ui.wakeMachineWithSaver)
    }

    @Test
    fun `the constructor stays clear of the JVM's argument limit`() {
        val n = MainUiState::class.primaryConstructor!!.parameters.size
        // The generated copy and constructor take each parameter plus default
        // masks; #879 failed at 243. Group fields (#880) instead of adding.
        assertTrue(n <= 235, "MainUiState has $n constructor parameters: add a group (#880), not a field")
    }
}
