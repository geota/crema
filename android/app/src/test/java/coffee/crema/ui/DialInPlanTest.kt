package coffee.crema.ui

import coffee.crema.core.BrewOverrides
import coffee.crema.core.DialInContext
import coffee.crema.core.DialInPlan
import coffee.crema.core.DialInShot
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Test
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * "Start from this shot" (#610): every plan in the shared vector file
 * (core/de1-domain/tests/fixtures/conformance/dial_in_from_shot.json) goes
 * through Brew's apply step. The steps have no settings call, so the plan
 * reaches no global setting; [DialInVmTest] checks the same through the view
 * model.
 */
class DialInPlanTest {
    private val vectors = File("../../core/de1-domain/tests/fixtures/conformance/dial_in_from_shot.json")

    private class Recorder : DialInSteps {
        val calls = mutableListOf<String>()
        override fun activateBean(id: String) { calls += "bean $id" }
        override fun activateGrinder(id: String) { calls += "grinder $id" }
        override fun loadProfile(id: String) { calls += "profile $id" }
        override fun setGrind(grind: String) { calls += "grind $grind" }
        override fun adjustBrew(overrides: BrewOverrides, profileId: String?) { calls += "brew $overrides" }
        override fun notify(message: String) { calls += "notify $message" }
    }

    @Test
    fun `every vector's plan applies in order and nothing else`() {
        val cases = coreJson.parseToJsonElement(vectors.readText()).jsonObject.getValue("cases").jsonArray
        assertTrue(cases.isNotEmpty())
        for (c in cases.map { it.jsonObject }) {
            val name = c.getValue("name").jsonPrimitive.content
            val input = c.getValue("input") as JsonObject
            val plan = dialInPlan(
                coreJson.decodeFromJsonElement(DialInShot.serializer(), input.getValue("shot")),
                coreJson.decodeFromJsonElement(DialInContext.serializer(), input.getValue("live")),
            )
            assertEquals(coreJson.decodeFromJsonElement(DialInPlan.serializer(), c.getValue("expected")), plan, name)

            val r = Recorder()
            applyDialInPlan(plan, r)
            val want = buildList {
                if (plan.apply) {
                    plan.beanId?.let { add("bean $it") }
                    plan.grinderId?.let { add("grinder $it") }
                    plan.profileId?.let { add("profile $it") }
                    plan.grind?.let { add("grind $it") }
                    if (plan.overrides != BrewOverrides()) add("brew ${plan.overrides}")
                }
                add("notify ${plan.message}")
            }
            assertEquals(want, r.calls, name)
        }
    }

    @Test
    fun `the steps have no settings call`() {
        val steps = DialInSteps::class.java.declaredMethods.map { it.name }.toSet()
        assertEquals(setOf("activateBean", "activateGrinder", "loadProfile", "setGrind", "adjustBrew", "notify"), steps)
    }
}
