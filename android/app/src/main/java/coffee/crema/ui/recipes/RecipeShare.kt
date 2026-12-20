package coffee.crema.ui.recipes

import coffee.crema.brew.CoreJson
import coffee.crema.core.RecipeFileLimits
import coffee.crema.core.Container
import coffee.crema.core.Grinder
import coffee.crema.core.RecipeShareSheet
import coffee.crema.ui.coreJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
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

/** One reference the import matched (a profile, a coffee, a grinder, a vessel). */
data class ImportMatchLine(val key: String, val name: String?, val required: Boolean, val matched: Boolean)

/** What an import would bring, as the preview shows it; [raw] goes back to apply unchanged. */
data class RecipeImportPreview(
    val raw: JsonObject,
    val format: String,
    val name: String,
    val matches: List<ImportMatchLine>,
    val clashes: List<String>,
    val unknownParts: List<String>,
    /** What to say of the steps Crema will skip; null = it knows every step. */
    val skipNote: String?,
    val needsNewerCrema: Boolean,
) {
    /** How many profiles the recipe uses: an import needs a fresh id for each. */
    val profileCount: Int get() = matches.count { it.key == "profile" || it.key.startsWith("profile:") }
}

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
            putJsonArray("grinders") {
                for (g in grinders) addJsonObject { put("id", g.id); put("name", g.name); put("presetId", g.presetId) }
            }
            putJsonArray("containers") {
                for (c in containers) addJsonObject { put("id", c.id); put("name", c.name); put("emptyWeightG", c.emptyG) }
            }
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
     * [recipeIds] and the core [profilesJson]. Null with the core's reason
     * when it can't be read at all.
     */
    fun preview(
        core: (String, String) -> String,
        text: String,
        recipeNames: List<String>,
        recipeIds: List<String>,
        profilesJson: List<String>,
    ): Result<RecipeImportPreview> = runCatching {
        val input = buildJsonObject {
            put("text", text)
            put(
                "library",
                buildJsonObject {
                    putJsonArray("recipeNames") { recipeNames.forEach { add(JsonPrimitive(it)) } }
                    putJsonArray("recipeIds") { recipeIds.forEach { add(JsonPrimitive(it)) } }
                    put("profiles", JsonArray(profilesJson.map { CoreJson.parseToJsonElement(it) }))
                    put("coffees", JsonArray(emptyList()))
                    put("grinders", JsonArray(emptyList()))
                    put("containers", JsonArray(emptyList()))
                },
            )
        }
        val o = CoreJson.parseToJsonElement(core("recipe_import_preview", input.toString())).jsonObject
        RecipeImportPreview(
            raw = o,
            format = o.str("format").orEmpty(),
            name = o.str("name").orEmpty(),
            matches = o["matches"]?.jsonArray.orEmpty().map { m ->
                val mo = m.jsonObject
                ImportMatchLine(
                    key = mo.str("key").orEmpty(),
                    name = mo.str("name"),
                    required = mo["required"]?.jsonPrimitive?.booleanOrNull == true,
                    matched = mo["suggestedId"].let { it != null && it !is JsonNull },
                )
            },
            clashes = o["clashes"]?.jsonArray.orEmpty().mapNotNull { it.jsonPrimitive.contentOrNull },
            unknownParts = o["unknownParts"]?.jsonArray.orEmpty().mapNotNull { it.jsonPrimitive.contentOrNull },
            skipNote = o.str("skipNote"),
            needsNewerCrema = o["needsNewerCrema"]?.jsonPrimitive?.booleanOrNull == true,
        )
    }

    /**
     * Apply [preview] with the defaults (each unique suggestion taken, an
     * embedded profile with no match added as a new copy): the recipes and
     * profiles to write. [newProfileIds] has a fresh id per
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
                    put("references", JsonObject(emptyMap()))
                },
            )
        }
        val o = CoreJson.parseToJsonElement(core("recipe_import_apply", input.toString())).jsonObject
        RecipeImportResult(
            recipes = o["recipes"]?.jsonArray.orEmpty().map { it.toString() },
            profiles = o["profiles"]?.jsonArray.orEmpty().map { it.toString() },
        )
    }

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content

}
