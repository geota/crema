package coffee.crema.brew

import coffee.crema.core.BrewRecipe
import coffee.crema.core.defaultBuiltinRecipeId
import coffee.crema.core.duplicateRecipeJson

/*
 * The recipe library's shell rules (built-in brew recipes). Built-ins are the
 * core's bundled, credited catalogue — read-only, never persisted, never
 * backed up — mirroring built-in DE1 profiles: identified by catalogue
 * membership, hidden (not deleted) through a persisted id set, and edited
 * only through a credited copy. Pure Kotlin; the core calls are injectable
 * FFI lambdas so the rules are JVM-testable. The store's own rules (the
 * migration, defaults from last-used times) are [RecipeLibraryStore]'s.
 */
object RecipeLibraryRules {
    /**
     * The recipe [method] opens on: its default pointer when that still
     * resolves (a live user recipe, or a built-in — hidden or not), else the
     * method's default built-in, else none (espresso, drip, free text).
     */
    fun defaultFor(
        method: String,
        userRecipes: List<BrewRecipe>,
        builtins: List<BrewRecipe>,
        lastByMethod: Map<String, String>,
        defaultBuiltinId: (String) -> String? = ::defaultBuiltinRecipeId,
    ): BrewRecipe? {
        val pointed = lastByMethod[method]?.let { id -> find(id, userRecipes, builtins) }
        return pointed ?: defaultBuiltinId(method)?.let { id -> builtins.firstOrNull { it.id == id } }
    }

    /** A live user recipe or a built-in by id. */
    fun find(id: String, userRecipes: List<BrewRecipe>, builtins: List<BrewRecipe>): BrewRecipe? =
        userRecipes.firstOrNull { it.id == id && it.deletedAt == null } ?: builtins.firstOrNull { it.id == id }

    /** Whether [id] is a built-in (catalogue membership, like `isBuiltinProfile`). */
    fun isBuiltin(id: String, builtins: List<BrewRecipe>): Boolean = builtins.any { it.id == id }

    /**
     * An editable copy — the core's `duplicate_recipe`: fresh id, "<name>
     * (copy)", credit "Adapted from …", same source URL.
     */
    fun duplicate(
        source: BrewRecipe,
        newId: String,
        nowMs: Long,
        core: (String, String, Long) -> String = ::duplicateRecipeJson,
    ): BrewRecipe = CoreJson.decodeFromString(
        BrewRecipe.serializer(),
        core(CoreJson.encodeToString(BrewRecipe.serializer(), source), newId, nowMs),
    )
}
