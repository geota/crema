package coffee.crema.history

import coffee.crema.core.doseProvenanceLineJson
import coffee.crema.core.editShotDoseJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

/*
 * A shot's dose and where it came from (#666, X43): shot detail's dose line
 * and the dose edit, both the core's rules, so the shells word and save them
 * the same way (web: `#lib/history/dose-edit.ts`).
 */

private val doseJson = Json { ignoreUnknownKeys = true }

/** What the core's `edit_shot_dose` changes on a shot: the new dose and its source. */
data class EditedDose(val doseG: Float?, val doseSource: String?)

/**
 * The dose with its source, as shot detail shows it (the core's
 * `dose_provenance_line`): "18.1 g · weighed on Lunar", "18.0 g · typed",
 * "18.0 g · from profile", "18.4 g · typed (weighed 18.1 g)". Just the dose
 * with no source; null with no dose. [doseG] and [doseSource] default to the
 * shot's; shot detail passes an unsaved edit's to preview it.
 */
fun ShotMeta.doseProvenanceLine(
    weightUnit: String,
    doseG: Float? = this.doseG,
    doseSource: String? = this.doseSource,
): String? = doseProvenance(weightUnit, doseG, doseSource, "line")

/**
 * Where the dose came from, as shot detail shows it under the dose stepper
 * (the core's `source`): "typed (weighed 18.1 g)", "weighed on Lunar",
 * "from profile"; null with no dose or no source.
 */
fun ShotMeta.doseProvenanceSource(
    weightUnit: String,
    doseG: Float? = this.doseG,
    doseSource: String? = this.doseSource,
): String? = doseProvenance(weightUnit, doseG, doseSource, "source")

private fun ShotMeta.doseProvenance(weightUnit: String, doseG: Float?, doseSource: String?, field: String): String? {
    val input = buildJsonObject {
        put("dose", doseG)
        put("doseSource", doseSource)
        doseWeighed?.let { put("doseWeighed", it) }
        put("weightUnit", weightUnit)
    }
    return runCatching {
        val out = doseJson.parseToJsonElement(doseProvenanceLineJson(input.toString())).jsonObject
        (out[field] as? JsonPrimitive)?.contentOrNull
    }.getOrNull()
}

/**
 * The core's `edit_shot_dose` for this shot and [doseG]: the new dose (null
 * when [doseG] isn't a positive number) and its source, `"typed"`. Only the
 * fields the rule reads cross the bridge, and only the two it changes come
 * back, so nothing else on the row can be lost on the way.
 */
fun ShotMeta.editedDose(doseG: Float): EditedDose {
    val input = buildJsonObject {
        putJsonObject("shot") {
            put("formatVersion", 3)
            put("id", id)
            put("completedAt", completedAtMs)
            putJsonObject("record") {
                put("duration", durationMs)
                putJsonArray("samples") {}
            }
            putJsonObject("metadata") {
                put("dose", this@editedDose.doseG)
                put("yieldOut", yieldG)
            }
        }
        put("doseG", doseG)
    }
    val meta = doseJson.parseToJsonElement(editShotDoseJson(input.toString()))
        .jsonObject["shot"]?.jsonObject?.get("metadata") as? JsonObject
    return EditedDose(
        doseG = (meta?.get("dose") as? JsonPrimitive)?.contentOrNull?.toFloatOrNull(),
        doseSource = (meta?.get("doseSource") as? JsonPrimitive)?.contentOrNull,
    )
}
