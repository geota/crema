package coffee.crema.brew

import coffee.crema.ui.coreJson
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * The Android guided-brew store fixture for the recipe migration (#832,
 * recipes-unified §8): `core/de1-domain/tests/fixtures/recipes/android-brew-recipes.json`
 * is a `brew-recipes.json` as [RecipeFileStore] wrote it before unified
 * recipes (made with the editor of that time, since deleted). The core's
 * `recipe_store_load` vectors migrate this file.
 */
class RecipeStoreFixtureTest {
    private val fixture = File("../../core/de1-domain/tests/fixtures/recipes/android-brew-recipes.json")

    @Test
    fun `the fixture reads as the store's file and is written back the same`() {
        val json = coreJson.parseToJsonElement(fixture.readText())
        val read = coreJson.decodeFromJsonElement(RecipeFileStore.Envelope.serializer(), json)
        assertEquals(4, read.recipes.size)
        assertEquals(json, coreJson.encodeToJsonElement(RecipeFileStore.Envelope.serializer(), read))
    }
}
