package coffee.crema.ui.recipes

import coffee.crema.brew.CoreJson
import coffee.crema.core.RecipeFileLimits
import coffee.crema.core.Container
import coffee.crema.core.Grinder
import coffee.crema.core.ImportRow
import coffee.crema.core.RecipeShareSheet
import coffee.crema.core.RecipeSummary
import coffee.crema.core.StepKindName
import coffee.crema.core.ViewUnits
import coffee.crema.history.coffeeKey
import coffee.crema.ui.MainUiState
import coffee.crema.ui.coreJson
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import java.io.InputStream

/*
 * Crema's share file and import (recipes-unified §7.3, R11). All mapping is
 * the core's: `recipe_share_formats` writes the recipe for Crema, decaid and
 * Decenza and says what each file holds; `recipe_import_preview` reads that file (or
 * a DSx2 favourite, a Decenza recipe) against the library, and
 * `recipe_import_apply` turns the preview and the person's choices into
 * recipes and profiles to write. The shell only reads and writes files.
 */

/** The open share sheet: the recipe's [name] and hand-brew [method], and its formats. */
data class RecipeSharing(val name: String, val method: String?, val sheet: RecipeShareSheet)

/** What an import would bring, as the preview shows it; [raw] goes back to apply unchanged. */
data class RecipeImportPreview(
    val raw: JsonObject,
    val fileName: String,
    val format: String,
    /** "decaid workflow". */
    val formatLabel: String,
    val name: String,
    /** What becomes of each thing the file names, in the core's words. */
    val rows: List<ImportRow>,
    /** The recipe as a library row shows it; null = this build can't make it. */
    val summary: RecipeSummary?,
    /** Its steps' kinds, in order; null = made on a newer Crema. */
    val steps: List<StepKindName?>,
    /** How many profiles the recipe uses: an import needs a fresh id for each. */
    val profileCount: Int,
    val needsNewerCrema: Boolean,
    /** The person's choice per row that asks: an id, null for none of them. */
    val picks: Map<String, String?> = emptyMap(),
) {
    /** Every row that asks has its answer. */
    val settled: Boolean get() = rows.all { r -> r.choice?.let { it.key in picks } ?: true }
}

/** The coffees with an open bag, by the core's key, with their bags. */
internal fun openCoffees(s: MainUiState): List<ImportCoffee> =
    s.beans.filter { it.archivedAt == null && it.deletedAt == null }
        .groupBy { b -> b.roasterId?.let { id -> s.roasters.firstOrNull { it.id == id }?.name }.let { coffeeKey(b.name, it) to it } }
        .mapNotNull { (of, bags) -> of.first?.let { ImportCoffee(it, bags.first().name, of.second, bags.map { b -> b.id }) } }

/** A coffee an import may match: its key, name, roaster and open bags. */
internal data class ImportCoffee(val key: String, val name: String, val roaster: String?, val bagIds: List<String>)

/** What an applied import writes: the recipe documents and the custom profiles (core JSON). */
data class RecipeImportResult(val recipes: List<String>, val profiles: List<String>)

object RecipeShare {
    /**
     * [doc] in every format it can be shared in: [profilesJson] are the custom
     * profiles (core JSON), [grinders] and [containers] the library's, which
     * the files name. Null when the core can't share it.
     */
    fun formats(
        core: (String, String) -> String,
        doc: JsonObject,
        profilesJson: List<String>,
        grinders: List<Grinder> = emptyList(),
        containers: List<Container> = emptyList(),
    ): RecipeSharing? = runCatching {
        val input = buildJsonObject {
            put("doc", doc)
            put("profiles", JsonArray(profilesJson.map { CoreJson.parseToJsonElement(it) }))
            putGrinders(grinders)
            putContainers(containers)
        }
        RecipeSharing(
            name = doc.str("name")?.takeIf { it.isNotBlank() } ?: "recipe",
            method = (doc["brew"] as? JsonObject)?.str("method"),
            sheet = coreJson.decodeFromString(RecipeShareSheet.serializer(), core("recipe_share_formats", input.toString())),
        )
    }.getOrNull()

    /**
     * A recipe file's text, read no further than one byte past the core's cap:
     * enough for [preview] to say it is too large, whatever its size.
     */
    fun readFile(core: (String, String) -> String, file: InputStream): String {
        val limits = CoreJson.decodeFromString<RecipeFileLimits>(core("recipe_file_limits", "{}"))
        val bytes = ByteArray(limits.maxBytes.toInt() + 1)
        var size = 0
        while (size < bytes.size) {
            val n = file.read(bytes, size, bytes.size - size)
            if (n < 0) break
            size += n
        }
        return bytes.decodeToString(0, size)
    }

    /**
     * The preview of importing [text] into a library with [recipeNames],
     * [recipeIds], the core [profilesJson] (built-ins too) and the live
     * [coffees], [grinders] and [containers]. A failure with the core's
     * reason when it can't be read at all.
     */
    internal fun preview(
        core: (String, String) -> String,
        text: String,
        recipeNames: List<String>,
        recipeIds: List<String>,
        profilesJson: Collection<String>,
        coffees: List<ImportCoffee> = emptyList(),
        grinders: List<Grinder> = emptyList(),
        containers: List<Container> = emptyList(),
        units: ViewUnits = ViewUnits(weight = "g", temp = "C"),
        fileName: String = "",
    ): Result<RecipeImportPreview> = runCatching {
        val input = buildJsonObject {
            put("text", text)
            put(
                "library",
                buildJsonObject {
                    putJsonArray("recipeNames") { recipeNames.forEach { add(JsonPrimitive(it)) } }
                    putJsonArray("recipeIds") { recipeIds.forEach { add(JsonPrimitive(it)) } }
                    put("profiles", JsonArray(profilesJson.map { CoreJson.parseToJsonElement(it) }))
                    putJsonArray("coffees") {
                        for (c in coffees) addJsonObject {
                            put("coffeeKey", c.key); put("name", c.name); put("roaster", c.roaster)
                            putJsonArray("bagIds") { c.bagIds.forEach { add(JsonPrimitive(it)) } }
                        }
                    }
                    putGrinders(grinders)
                    putContainers(containers)
                },
            )
            put("units", coreJson.encodeToJsonElement(ViewUnits.serializer(), units))
        }
        val o = CoreJson.parseToJsonElement(core("recipe_import_preview", input.toString())).jsonObject
        RecipeImportPreview(
            raw = o,
            fileName = fileName,
            format = o.str("format").orEmpty(),
            formatLabel = o.str("formatLabel").orEmpty(),
            name = o.str("name").orEmpty(),
            rows = coreJson.decodeFromJsonElement(ListSerializer(ImportRow.serializer()), o.getValue("rows")),
            summary = o["summary"]?.takeIf { it !is JsonNull }?.let { coreJson.decodeFromJsonElement(RecipeSummary.serializer(), it) },
            steps = o["steps"]?.jsonArray.orEmpty().map { s ->
                val kind = (s as? JsonObject)?.str("kind")
                StepKindName.entries.firstOrNull { it.string == kind }
            },
            profileCount = o["matches"]?.jsonArray.orEmpty().count { m ->
                m.jsonObject.str("key").let { it == "profile" || it?.startsWith("profile:") == true }
            },
            needsNewerCrema = o["needsNewerCrema"]?.jsonPrimitive?.booleanOrNull == true,
        )
    }

    /**
     * Apply [preview] with the person's [RecipeImportPreview.picks], and the
     * rest as its rows say: the recipes and profiles to write. [newProfileIds] has a fresh id per
     * [RecipeImportPreview.profileCount].
     */
    fun apply(
        core: (String, String) -> String,
        preview: RecipeImportPreview,
        recipeId: String,
        newProfileIds: List<String>,
        nowMs: Long,
    ): Result<RecipeImportResult> = runCatching {
        val input = buildJsonObject {
            put("preview", preview.raw)
            put(
                "choices",
                buildJsonObject {
                    put("recipeId", recipeId)
                    put("nowMs", nowMs)
                    putJsonArray("newProfileIds") { newProfileIds.forEach { add(JsonPrimitive(it)) } }
                    put("grindBagId", JsonNull)
                    put("references", JsonObject(preview.picks.mapValues { JsonPrimitive(it.value) }))
                },
            )
        }
        val o = CoreJson.parseToJsonElement(core("recipe_import_apply", input.toString())).jsonObject
        RecipeImportResult(
            recipes = o["recipes"]?.jsonArray.orEmpty().map { it.toString() },
            profiles = o["profiles"]?.jsonArray.orEmpty().map { it.toString() },
        )
    }

    private fun JsonObjectBuilder.putGrinders(grinders: List<Grinder>) = putJsonArray("grinders") {
        for (g in grinders) addJsonObject { put("id", g.id); put("name", g.name); put("presetId", g.presetId) }
    }

    private fun JsonObjectBuilder.putContainers(containers: List<Container>) = putJsonArray("containers") {
        for (c in containers) addJsonObject { put("id", c.id); put("name", c.name); put("emptyWeightG", c.emptyG) }
    }

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content

}
