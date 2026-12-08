package coffee.crema.visualizer

import coffee.crema.core.ShotPatchInputs
import coffee.crema.core.visualizerShotPatchJson
import coffee.crema.history.StoredShot
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** The edit PATCH carries the shot's dose as `bean_weight` (#899), on a free account too. */
class DosePatchTest {
    private fun body(inputs: ShotPatchInputs): JsonObject =
        Json.parseToJsonElement(
            visualizerShotPatchJson(Json.encodeToString(ShotPatchInputs.serializer(), inputs), false)!!,
        ) as JsonObject

    @Test
    fun `the patch carries the dose as bean_weight`() {
        val shot = StoredShot(id = "shot:1", completedAtMs = 1, durationMs = 1, doseG = 18.2f, grindSetting = "14")
        val inputs = shotPatchInputs(shot, includeNotes = false, defaultPrivacy = null)
        assertEquals("18.2", body(inputs)["bean_weight"].toString())
    }

    @Test
    fun `a barista-only patch leaves the dose alone`() {
        val shot = StoredShot(id = "shot:1", completedAtMs = 1, durationMs = 1, doseG = 18.2f, barista = "Sam")
        val inputs = shotPatchInputs(shot, includeNotes = false, defaultPrivacy = null, sendBarista = true, sendJournal = false)
        assertNull(inputs.beanWeight)
        assertNull(body(inputs)["bean_weight"])
    }
}
