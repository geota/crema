package coffee.crema.beans

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * "Duplicate roaster" (#635): the shell hands the roaster and the live names
 * to the core's `duplicate_roaster` and stores what comes back. The rule is
 * pinned by the core tests and the shared `duplicate_roaster` conformance
 * vector (which Android's ConformanceTest replays); this pins the wiring.
 */
class RoasterDuplicateTest {
    private val source = newRoaster("Sey", 1).copy(id = "roaster:a", visualizerId = "vis-1", canonicalRoasterId = "roaster:b")

    private val coreOut = """{"id":"roaster:copy","name":"Sey (copy 2)","website":null,"imageUrl":null,"city":null,"country":null,"notes":"","canonicalRoasterId":null,"catalogueRoasterId":null,"visualizerId":null,"deletedAt":null,"metadata":{},"createdAt":1000,"updatedAt":1000}"""

    @Test
    fun `duplicate sends the roaster and the names, and returns the core's copy`() {
        var sent = ""
        val copy = duplicateRoaster(source, listOf("Sey", "Sey (copy)"), nowMs = 1000, newId = "roaster:copy") { sent = it; coreOut }
        val obj = Json.parseToJsonElement(sent).jsonObject
        assertEquals("roaster:a", obj.getValue("source").jsonObject.getValue("id").jsonPrimitive.content)
        assertEquals(listOf("Sey", "Sey (copy)"), obj.getValue("existingNames").jsonArray.map { it.jsonPrimitive.content })
        assertEquals("roaster:copy", obj.getValue("newId").jsonPrimitive.content)
        assertEquals(1000L, obj.getValue("nowMs").jsonPrimitive.content.toLong())
        assertEquals("Sey (copy 2)", copy.name)
        assertNull(copy.visualizerId)
        assertNull(copy.canonicalRoasterId)
    }

    @Test
    fun `duplicate mints a fresh roaster id by default`() {
        var sent = ""
        duplicateRoaster(source, listOf("Sey"), nowMs = 1000) { sent = it; coreOut }
        val id = Json.parseToJsonElement(sent).jsonObject.getValue("newId").jsonPrimitive.content
        assertTrue(id.startsWith("roaster:") && id != source.id)
    }
}
