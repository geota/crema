package coffee.crema.brew

import androidx.annotation.VisibleForTesting
import coffee.crema.core.BrewRecipe
import coffee.crema.core.CustomBrewMethod
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.eraseStore
import coffee.crema.persist.inSaveOrder
import coffee.crema.persist.loadStore
import coffee.crema.persist.saveItem
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.io.File

/**
 * The guided-brew store from before the unified library (issue #10):
 * `filesDir/brew-recipes.json`, one envelope of `BrewRecipe`s, the
 * per-method default pointers, the hidden built-in ids and the user's own
 * brewing methods.
 *
 * Since R12 (recipes-unified §8) it is **read-only**: [RecipeLibraryStore]
 * migrates it once and never writes or removes it (it stays for one
 * release). It is read raw, never through `BrewRecipe`, so a key the old
 * type doesn't know still reaches the migration. A damaged copy is kept
 * aside, as every store's is, and only Erase all data deletes it.
 */
class RecipeFileStore(private val dir: File) {
    /** The envelope as the app wrote it before R12 (fixtures and tests). */
    @Serializable
    data class Envelope(
        val recipes: List<BrewRecipe> = emptyList(),
        val lastUsedByMethod: Map<String, String> = emptyMap(),
        /** Built-in recipe ids the user hid from the library + picker. */
        val hiddenBuiltins: Set<String> = emptySet(),
        /** The user's own brewing methods (`custom:<uuid>`), tombstones kept. */
        val customMethods: List<CustomBrewMethod> = emptyList(),
    )

    /** The old store as the migration reads it. */
    data class Old(
        /** Every recipe row, as stored. */
        val recipes: List<JsonElement>,
        /** Method → recipe id; a pointer that isn't a string never named a recipe. */
        val pointers: Map<String, String>,
        val hiddenBuiltins: Set<String>,
        val customMethods: List<CustomBrewMethod>,
    )

    val file: File get() = File(dir, FILE_NAME)

    /** What the old store holds, with no side effect: nothing moved, recovered or written. */
    fun peek(): SafeLoad<Old> = SafeFile.peek(file, ::decode)

    /**
     * Keep a damaged old store aside (`.corrupt-…`, with the notice), as any
     * store's load does: the bytes stay on disk, and the next read finds none.
     */
    fun keepAside(): SafeLoad<Old> = loadStore(file, WHAT, decode = ::decode)

    /** Tests only: lay down the store a build from before R12 left. */
    @VisibleForTesting
    fun writeForTest(envelope: Envelope, json: Json) {
        check(saveItem(file, json.encodeToString(Envelope.serializer(), envelope)))
    }

    /** Delete the old store and every copy of it (Erase all data only). */
    suspend fun erase() {
        inSaveOrder(file) { eraseStore(file) }
    }

    companion object {
        const val FILE_NAME = "brew-recipes.json"
        const val WHAT = "brew recipes"

        /**
         * The envelope, raw. What it can't be (not an object, `recipes` not
         * a list, a method that won't decode) is a decode failure: the file
         * is damaged, as the old store read it.
         */
        fun decode(text: String): Old {
            val root = CoreJson.parseToJsonElement(text) as? JsonObject
                ?: throw IllegalArgumentException("brew recipes: not an object")
            val recipes = when (val r = root["recipes"]) {
                null, JsonNull -> emptyList()
                is JsonArray -> r.toList()
                else -> throw IllegalArgumentException("brew recipes: recipes is not a list")
            }
            val pointers = (root["lastUsedByMethod"] as? JsonObject).orEmpty()
                .mapNotNull { (m, id) -> (id as? JsonPrimitive)?.takeIf { it.isString }?.let { m to it.content } }
                .toMap()
            val hidden = (root["hiddenBuiltins"] as? JsonArray).orEmpty()
                .mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content }
                .toSet()
            val methods = root["customMethods"]?.takeIf { it is JsonArray }
                ?.let { CoreJson.decodeFromJsonElement(ListSerializer(CustomBrewMethod.serializer()), it) }
                .orEmpty()
            return Old(recipes, pointers, hidden, methods)
        }
    }
}
