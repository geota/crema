package coffee.crema.ui.recipes

import coffee.crema.brew.CoreJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlin.math.abs

/*
 * Save as recipe (recipes-unified §6.1, R11). The core's
 * `save_as_recipe_plan` says what a shot, a hand brew or a run offers, with
 * a default tick on each row; the Includes sheet lets the person change the
 * ticks; `recipe_from_plan` builds the recipe, which opens unsaved in the
 * editor. The shell names each row from the step's kind and its offset only.
 */

/** One row of the Includes sheet. */
data class SaveAsRow(val label: String, val detail: String?, val defaultTicked: Boolean)

/** A plan as the Includes sheet shows it; [raw] goes back to the core unchanged. */
data class SaveAsPlan(val raw: JsonObject, val rows: List<SaveAsRow>)

/** An open Includes sheet: who opened it, and the plan. */
data class SaveAsSheet(val owner: String, val plan: SaveAsPlan)

/** What the Includes sheet saves from: a shot or hand-brew row (wire JSON), or a run record. */
sealed interface SaveAsSource {
    data class Shot(val row: JsonObject) : SaveAsSource
    data class HandBrew(val row: JsonObject) : SaveAsSource
    data class Run(val run: JsonObject) : SaveAsSource
}

object RecipeSaveAs {
    fun plan(core: (String, String) -> String, source: SaveAsSource): Result<SaveAsPlan> = runCatching {
        val src = when (source) {
            is SaveAsSource.Shot -> buildJsonObject { put("kind", "shot"); put("shot", source.row) }
            is SaveAsSource.HandBrew -> buildJsonObject { put("kind", "handBrew"); put("shot", source.row) }
            is SaveAsSource.Run -> buildJsonObject { put("kind", "run"); put("run", source.run) }
        }
        val input = buildJsonObject {
            put("source", src)
            // Android keeps no capture ring of machine sessions yet: a shot offers its Shot step only.
            put("sessions", JsonArray(emptyList()))
        }
        val o = CoreJson.parseToJsonElement(core("save_as_recipe_plan", input.toString())).jsonObject
        SaveAsPlan(o, o["rows"]?.jsonArray.orEmpty().map { rowOf(it.jsonObject) })
    }

    /** The recipe document from [plan] with [ticked] rows, as JSON. */
    fun build(core: (String, String) -> String, plan: SaveAsPlan, ticked: List<Boolean>, id: String, now: Long): Result<String> = runCatching {
        val input = buildJsonObject {
            put("plan", plan.raw)
            put("ticked", JsonArray(ticked.map { JsonPrimitive(it) }))
            put("id", id)
            put("now", now)
        }
        core("recipe_from_plan", input.toString())
    }

    internal fun rowOf(row: JsonObject): SaveAsRow {
        val step = row["step"] as? JsonObject
        val kind = step?.get("kind")?.let { it as? JsonPrimitive }?.takeIf { it.isString }?.content.orEmpty()
        val offset = row["offsetS"]?.jsonPrimitive?.intOrNull
        return SaveAsRow(
            label = kindLabel(kind),
            detail = offset?.let { offsetText(it) },
            defaultTicked = row["defaultTicked"]?.jsonPrimitive?.booleanOrNull == true,
        )
    }

    internal fun kindLabel(kind: String): String = when (kind) {
        "shot" -> "Shot"
        "water" -> "Hot water"
        "steam" -> "Steam"
        "" -> "Step"
        else -> kind.replaceFirstChar { it.uppercase() }
    }

    /** "2:59 after" / "1:00 before" the source ended. */
    internal fun offsetText(s: Int): String {
        val a = abs(s)
        return "${a / 60}:${(a % 60).toString().padStart(2, '0')} ${if (s < 0) "before" else "after"}"
    }
}
