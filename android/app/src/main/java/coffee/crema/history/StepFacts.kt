package coffee.crema.history

import coffee.crema.core.StepSkip
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

/**
 * What Crema itself did to a shot's steps, which the core reads to say what
 * ended each one (`de1_domain::step_endings`). The core records them; the app
 * only carries them.
 */
@Serializable
data class StepFacts(
    /** The user stopped the shot from Crema (core `StoredShot.stop_by_user`). */
    val stopByUser: Boolean = false,
    /** The weight target that stopped it, grams (core `StoredShot.stop_target_g`). */
    val stopTargetG: Float? = null,
    /** The step skips Crema sent (core `StoredShot.step_skips`): null on a shot
     *  from before they were recorded, empty when it sent none. */
    val stepSkips: List<StepSkip>? = null,
    /** The first-step guard ran (core `StoredShot.first_step_guard`). */
    val firstStepGuard: Boolean = false,
)

/** [facts] as the core's `StoredShot` keys, each omitted when absent as the core does. */
internal fun JsonObjectBuilder.putStepFacts(facts: StepFacts) {
    if (facts.stopByUser) put("stopByUser", true)
    facts.stopTargetG?.let { put("stopTargetG", it) }
    facts.stepSkips?.let { skips ->
        putJsonArray("stepSkips") {
            skips.forEach { skip ->
                addJsonObject {
                    put("step", skip.step.toInt())
                    skip.grams?.let { put("grams", it) }
                }
            }
        }
    }
    if (facts.firstStepGuard) put("firstStepGuard", true)
}

/** The [StepFacts] of a core-shaped shot. */
internal fun stepFactsOf(o: JsonObject): StepFacts {
    fun flag(key: String) = (o[key] as? JsonPrimitive)?.booleanOrNull == true
    return StepFacts(
        stopByUser = flag("stopByUser"),
        stopTargetG = (o["stopTargetG"] as? JsonPrimitive)?.floatOrNull?.takeIf { it.isFinite() },
        stepSkips = (o["stepSkips"] as? JsonArray)?.mapNotNull { item ->
            val skip = item as? JsonObject ?: return@mapNotNull null
            val step = (skip["step"] as? JsonPrimitive)?.intOrNull?.takeIf { it in 0..255 } ?: return@mapNotNull null
            StepSkip(step = step.toUByte(), grams = (skip["grams"] as? JsonPrimitive)?.floatOrNull)
        },
        firstStepGuard = flag("firstStepGuard"),
    )
}
