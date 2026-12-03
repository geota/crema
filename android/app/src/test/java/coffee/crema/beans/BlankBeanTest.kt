package coffee.crema.beans

import coffee.crema.core.Bean
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Test
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * A new bag (#621): Add starts from the core's blank bag, the one web's New
 * and Quick add start from too. Every case in the shared vector file
 * (core/de1-domain/tests/fixtures/conformance/blank_bean.json) decodes to the
 * same [Bean] Android builds.
 */
class BlankBeanTest {
    private val json = Json { ignoreUnknownKeys = true }
    private val vectors = File("../../core/de1-domain/tests/fixtures/conformance/blank_bean.json")

    @Test
    fun `Android's blank bag is the vector's`() {
        val cases = json.parseToJsonElement(vectors.readText()).jsonObject.getValue("cases").jsonArray
        assertTrue(cases.isNotEmpty())
        for (c in cases.map { it.jsonObject }) {
            val input = c.getValue("input").jsonObject
            val bag = blankBean(nowMs = input.getValue("nowMs").jsonPrimitive.long, id = input.getValue("id").jsonPrimitive.content)
            assertEquals(json.decodeFromJsonElement(Bean.serializer(), c.getValue("expected")), bag, c.getValue("name").jsonPrimitive.content)
        }
    }

    @Test
    fun `a new bag is 250 g, tracked, with no roast date and no pin`() {
        val bag = newBean(name = "", roasterId = null, roastLevel = null, roastedOn = null, nowMs = 5L)
        assertEquals(250f, bag.bagSize)
        assertEquals(250f, bag.remaining)
        assertNull(bag.roastedOn)
        assertFalse(bag.favourite == true)
        assertTrue(bag.id.startsWith("bean:"))
        assertEquals(5L, bag.createdAt)
    }
}
