package coffee.crema.brew

import coffee.crema.core.BrewRecipe
import coffee.crema.core.BrewStep
import coffee.crema.core.BrewStepKind
import coffee.crema.core.StepAdvance
import coffee.crema.core.blankRecipeJson
import coffee.crema.core.builtinBrewRecipesJson
import coffee.crema.ui.brewlog.RecipeEditDraft
import coffee.crema.ui.coreJson
import java.io.File
import kotlinx.serialization.builtins.ListSerializer
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * The Android guided-brew store fixture for the recipe migration (#832,
 * recipes-unified §8): `core/de1-domain/tests/fixtures/recipes/android-brew-recipes.json`
 * is what [RecipeFileStore] writes to `brew-recipes.json`, made here by the
 * app's own code paths (the core's blank recipe and duplicate, the editor
 * draft's `toRecipe`, the store's [RecipeFileStore.Envelope] serializer with
 * the app's [coreJson]). The core's `recipe_store_load` vectors migrate this
 * file, so a change to how Android stores a recipe fails here first.
 *
 * Run with `UPDATE_RECIPE_FIXTURES=1` to rewrite the fixture after a
 * deliberate change.
 */
class RecipeStoreFixtureTest {
    private val fixture = File("../../core/de1-domain/tests/fixtures/recipes/android-brew-recipes.json")

    private fun builtin(id: String): BrewRecipe =
        coreJson.decodeFromString(ListSerializer(BrewRecipe.serializer()), builtinBrewRecipesJson()).first { it.id == id }

    private fun store(): RecipeFileStore.Envelope {
        // A new AeroPress recipe from the editor: renamed, a decimal dose,
        // one step relabelled and one added.
        val blank = coreJson.decodeFromString(
            BrewRecipe.serializer(),
            blankRecipeJson("aeropress", "recipe:0193a1b2-0000-7000-8000-00000000a001", 1_790_000_000_000),
        )
        val aero = RecipeEditDraft.of("profiles", blank, isNew = true)
            .copy(name = "  Morning AeroPress ", dose = 15.3, water = 230.0, temp = 88.0, notes = " Paper filter ")
            .updateStep(0) { it.copy(label = "Pour all the water") }
            .addStep()
            .updateStep(1) { it.copy(kind = BrewStepKind.Press, targetWaterG = null, durationS = 30, advance = StepAdvance.Manual) }
            .toRecipe()
            .copy(updatedAt = 1_790_000_000_500)
        // A copy of a built-in, through the core's duplicate, then edited.
        val v60 = RecipeEditDraft.of(
            "profiles",
            RecipeLibraryRules.duplicate(
                builtin("builtin:hoffmann-ultimate-v60"),
                "recipe:0193a1b2-0000-7000-8000-00000000a002",
                1_790_000_001_000,
            ),
            isNew = false,
        ).copy(dose = 30.0).toRecipe()
        // A step-less recipe (the editor removes every step), and a deleted one.
        val bare = RecipeEditDraft.of("brew", blank.copy(id = "recipe:0193a1b2-0000-7000-8000-00000000a003", method = "french_press"), isNew = false)
            .copy(name = "Press, no steps", steps = emptyList(), temp = 0.0)
            .toRecipe()
        val gone = aero.copy(
            id = "recipe:0193a1b2-0000-7000-8000-00000000a004",
            name = "Old one",
            steps = listOf(BrewStep(kind = BrewStepKind.Other, label = "Rinse the paper", advance = StepAdvance.Manual)),
            deletedAt = 1_790_000_002_000,
        )
        return RecipeFileStore.Envelope(
            recipes = listOf(aero, v60, bare, gone),
            lastUsedByMethod = mapOf("aeropress" to aero.id, "pourover" to "builtin:hoffmann-1-cup-v60"),
            hiddenBuiltins = setOf("builtin:hoffmann-moka"),
        )
    }

    @Test
    fun `the android store fixture is what RecipeFileStore writes`() {
        val written = coreJson.encodeToString(RecipeFileStore.Envelope.serializer(), store())
        if (System.getenv("UPDATE_RECIPE_FIXTURES") != null) fixture.writeText(written + "\n")
        assertEquals(coreJson.parseToJsonElement(fixture.readText()), coreJson.parseToJsonElement(written))
    }
}
