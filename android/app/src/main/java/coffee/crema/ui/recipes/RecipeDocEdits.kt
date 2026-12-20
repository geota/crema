package coffee.crema.ui.recipes

import coffee.crema.brew.CoreJson
import coffee.crema.core.EditRefusal
import coffee.crema.core.RecipeEditOp
import coffee.crema.core.RecipeEditOpAddStepInner
import coffee.crema.core.RecipeEditorView
import coffee.crema.core.RecipeFacts
import coffee.crema.core.RecipeTemplateInfo
import coffee.crema.core.StepKindName
import coffee.crema.core.TemplateCtx
import coffee.crema.core.ViewUnits
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

/*
 * The recipe editor's draft (recipes-unified §6, R11): the recipe as an
 * opaque document the core edits and draws. Every change is a core op
 * (`recipe_edit`), which returns the next document, its `RecipeEditorView`
 * and the op that puts it back; dirtiness is the core's `recipe_dirty`. The
 * shell never decodes a recipe (§2.1): it keeps the document as JSON and
 * shows the view.
 *
 * Nothing autosaves. Save writes the document to the library store whole;
 * leaving with changes asks once (the hosts' confirm-leave).
 */

/**
 * Typed core values go through the VM's [coffee.crema.ui.coreJson]: it reads
 * `YieldTarget` tagged `mode`, as the core writes it, which the generated
 * types alone can't. Raw documents stay [CoreJson] elements.
 */
private val TypedJson get() = coffee.crema.ui.coreJson

/** A copy's credit prefix (the core's `ADAPTED_FROM`, brew_builtin.rs). */
private const val ADAPTED_FROM = "Adapted from "

/** Where the editor was opened from: its host draws it, the others don't. */
object RecipeDocOwner {
    const val PROFILES = "profiles"
    const val BREW = "brew"
    const val HISTORY = "history"
}

/** The open recipe, as the editor shows it. */
data class RecipeDocDraft(
    val owner: String,
    /** The document as stored, or as it opened when not stored yet. */
    val saved: JsonElement,
    val doc: JsonElement,
    val view: RecipeEditorView,
    /** Not in the library yet: Save adds it (a new recipe, Save as recipe, an import). */
    val isNew: Boolean,
    val dirty: Boolean,
    /** The last removal's undo, for its snackbar; cleared by the next op. */
    val undo: RecipeEditOp? = null,
    /** Why the last op changed nothing, until the next one. */
    val refused: EditRefusal? = null,
    /** The step whose sheet is open. */
    val sheet: String? = null,
) {
    val id: String get() = view.id

    /** The grinder models it keeps settings for, as stored. */
    internal fun grinderModels(): List<String> = ((doc as? JsonObject)?.get("grinderSettings") as? JsonArray).orEmpty()
        .mapNotNull { ((it as? JsonObject)?.get("grinderModel") as? JsonPrimitive)?.content }

    /** Its Steam steps as stored, by id. */
    internal fun steamSteps(): List<Pair<String, String>> = view.steps.filter { it.kind == StepKindName.Steam }.mapNotNull { s ->
        val step = ((doc as? JsonObject)?.get("steps") as? JsonArray)?.firstOrNull { ((it as? JsonObject)?.get("id") as? JsonPrimitive)?.content == s.id }
        step?.let { s.id to it.toString() }
    }
}

/**
 * The editor's state and its core calls. [docOf] reads a stored recipe (or
 * a built-in, converted), [putDoc] writes one whole, [remove] tombstones one.
 */
class RecipeDocEdits(
    private val core: (String, String) -> String,
    private val facts: () -> RecipeFacts,
    private val units: () -> ViewUnits,
    private val docOf: (String) -> String?,
    private val putDoc: (String) -> Boolean,
    private val remove: (String) -> Boolean,
    private val newId: () -> String,
    private val clock: () -> Long,
) {
    private val _state = MutableStateFlow<RecipeDocDraft?>(null)
    val state: StateFlow<RecipeDocDraft?> = _state.asStateFlow()

    /** Recipe [id] as the core draws it, without opening it: the runner's view before a run is armed. */
    fun preview(id: String): RecipeEditorView? {
        val doc = docOf(id)?.let { runCatching { CoreJson.parseToJsonElement(it) }.getOrNull() } ?: return null
        return view(doc)
    }

    /** [preview]'s steps. */
    fun previewSteps(id: String): List<coffee.crema.core.StepView>? = preview(id)?.steps

    /**
     * Stored recipe [id] as its Library card and picker row draw it: the
     * core's summary (its hand brew's method, dose and water) and its steps'
     * labels. Without them when it can't be read.
     */
    fun card(id: String, name: String, method: String?): coffee.crema.ui.DocRecipe {
        val doc = docOf(id)?.let { runCatching { CoreJson.parseToJsonElement(it) }.getOrNull() }
            ?: return coffee.crema.ui.DocRecipe(id, name, method)
        val summary = runCatching {
            val input = buildJsonObject {
                put("doc", doc)
                put("units", TypedJson.encodeToJsonElement(ViewUnits.serializer(), units()))
            }
            TypedJson.decodeFromString(coffee.crema.core.RecipeSummary.serializer(), core("recipe_summary", input.toString()))
        }.getOrNull()
        return coffee.crema.ui.DocRecipe(id, name, method, summary, view(doc)?.steps?.map { it.label }.orEmpty())
    }

    /**
     * A copy of stored recipe [id], stored and opened in the editor: a fresh
     * id, "<name> (copy)", credited "Adapted from …", unpinned and never
     * made — the core's `duplicate_recipe` rule for a guided recipe, on the
     * document. False when it can't be read or stored.
     */
    fun duplicate(owner: String, id: String): Boolean {
        val doc = docOf(id)?.let { runCatching { CoreJson.parseToJsonElement(it) }.getOrNull() } as? JsonObject ?: return false
        val now = clock()
        val name = (doc["name"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.trim().orEmpty()
        val credit = (doc["credit"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.trim()?.takeIf { it.isNotEmpty() }
        val copy = JsonObject(
            doc.filterKeys { it !in setOf("pinRank", "lastUsedAt", "deletedAt") } + mapOf(
                "id" to JsonPrimitive(newId()),
                "name" to JsonPrimitive("$name (copy)"),
                "createdAt" to JsonPrimitive(now),
                "updatedAt" to JsonPrimitive(now),
            ) + (credit?.let { mapOf("credit" to JsonPrimitive(if (it.startsWith(ADAPTED_FROM)) it else ADAPTED_FROM + it)) } ?: emptyMap()),
        )
        val stored = store(copy.toString()) ?: return false
        return open(owner, stored)
    }

    /** The stored recipe (or built-in) [id], or null. */
    fun stored(id: String): JsonObject? = docOf(id)?.let { runCatching { CoreJson.parseToJsonElement(it) }.getOrNull() } as? JsonObject

    fun open(owner: String, id: String): Boolean {
        val doc = stored(id) ?: return false
        return start(owner, doc, isNew = false)
    }

    /** A blank recipe: no steps, no name (the core suggests one as steps land). */
    fun openNew(owner: String): Boolean = start(owner, blank(newId(), clock()), isNew = true)

    /** A hand brew with one pour, for [method]. */
    fun openByHand(owner: String, method: String): Boolean =
        openNew(owner) && apply(RecipeEditOp.AddStep(RecipeEditOpAddStepInner(kind = StepKindName.Pour, method = method)))

    /** The drinks a new recipe can start from, in the core's order. */
    fun templates(): List<RecipeTemplateInfo> = runCatching {
        TypedJson.decodeFromString(ListSerializer(RecipeTemplateInfo.serializer()), core("recipe_templates", "{}"))
    }.getOrDefault(emptyList())

    /** The drink [slug], its Shot pinned as [ctx] says. False when the core makes none (a Shot with no profile). */
    fun openTemplate(owner: String, slug: String, ctx: TemplateCtx): Boolean {
        val input = buildJsonObject {
            put("slug", slug)
            put("ctx", TypedJson.encodeToJsonElement(TemplateCtx.serializer(), ctx))
            put("id", newId())
            put("nowMs", clock())
        }
        return runCatching { core("recipe_from_template", input.toString()) }.getOrNull()?.let { openUnsaved(owner, it) } ?: false
    }

    /** A recipe made elsewhere and not stored yet (Save as recipe, a template): Save adds it. */
    fun openUnsaved(owner: String, docJson: String): Boolean {
        val doc = runCatching { CoreJson.parseToJsonElement(docJson) }.getOrNull() ?: return false
        return start(owner, doc, isNew = true)
    }

    private fun start(owner: String, doc: JsonElement, isNew: Boolean): Boolean {
        val view = view(doc) ?: return false
        _state.value = RecipeDocDraft(owner, saved = doc, doc = doc, view = view, isNew = isNew, dirty = isNew && hasContent(view))
        return true
    }

    /**
     * Apply [op] to the open draft. A refused op leaves the document and
     * says why ([RecipeDocDraft.refused]). A removal keeps its undo for the
     * snackbar. False when nothing is open or the core failed.
     */
    fun apply(op: RecipeEditOp): Boolean {
        val d = _state.value ?: return false
        if (d.view.readOnly) return false
        val out = runCatching {
            val input = buildJsonObject {
                put("doc", d.doc)
                put("op", TypedJson.encodeToJsonElement(RecipeEditOp.serializer(), op))
                put("facts", TypedJson.encodeToJsonElement(RecipeFacts.serializer(), facts()))
                put("units", TypedJson.encodeToJsonElement(ViewUnits.serializer(), units()))
            }
            CoreJson.parseToJsonElement(core("recipe_edit", input.toString())).jsonObject
        }.getOrNull() ?: return false
        val doc = out["doc"] ?: return false
        val view = out["view"]?.let { runCatching { TypedJson.decodeFromJsonElement(RecipeEditorView.serializer(), it) }.getOrNull() } ?: return false
        val refused = out["refused"]?.takeIf { it !is JsonNull }?.let { runCatching { TypedJson.decodeFromJsonElement(EditRefusal.serializer(), it) }.getOrNull() }
        val undo = out["undo"]?.takeIf { it !is JsonNull }?.let { runCatching { TypedJson.decodeFromJsonElement(RecipeEditOp.serializer(), it) }.getOrNull() }
        _state.update { cur ->
            cur?.copy(
                doc = doc,
                view = view,
                dirty = dirty(cur.saved, doc, cur.isNew, view),
                undo = undo.takeIf { op is RecipeEditOp.RemoveStep },
                refused = refused,
                // A removed step's sheet closes with it.
                sheet = cur.sheet?.takeIf { id -> view.steps.any { it.id == id } },
            )
        }
        return refused == null
    }

    /** Put back the last removal. */
    fun undo(): Boolean {
        val op = _state.value?.undo ?: return false
        return apply(op)
    }

    /** Let the snackbar's undo go. */
    fun dropUndo() = _state.update { it?.copy(undo = null) }

    fun openSheet(stepId: String?) = _state.update { it?.copy(sheet = stepId) }

    fun close() {
        _state.value = null
    }

    /**
     * Save the draft to the library and close it: its id when written, null
     * when Save is blocked (an issue the view says blocks it) or the store
     * refused it.
     */
    fun save(): String? {
        val d = _state.value ?: return null
        if (d.view.readOnly || d.view.blocksSave) return null
        val stamped = (d.doc as? JsonObject)?.let { JsonObject(it + ("updatedAt" to JsonPrimitive(clock()))) } ?: return null
        if (!putDoc(stamped.toString())) return null
        _state.value = null
        return d.id
    }

    /** Store a finished recipe document as it is (an import): its id, or null when refused. */
    fun store(docJson: String): String? {
        val id = (runCatching { CoreJson.parseToJsonElement(docJson) }.getOrNull() as? JsonObject)
            ?.get("id")?.let { it as? JsonPrimitive }?.takeIf { it.isString }?.content ?: return null
        return id.takeIf { putDoc(docJson) }
    }

    /** Delete the open recipe (a tombstone) and close the editor. */
    fun delete(): Boolean {
        val d = _state.value ?: return false
        if (d.view.readOnly) return false
        if (!d.isNew && !remove(d.id)) return false
        _state.value = null
        return true
    }

    private fun view(doc: JsonElement): RecipeEditorView? = runCatching {
        val input = buildJsonObject {
            put("doc", doc)
            put("facts", TypedJson.encodeToJsonElement(RecipeFacts.serializer(), facts()))
            put("units", TypedJson.encodeToJsonElement(ViewUnits.serializer(), units()))
        }
        TypedJson.decodeFromString(RecipeEditorView.serializer(), core("recipe_editor_view", input.toString()))
    }.getOrNull()

    /** A recipe not stored yet is dirty once it holds something; a stored one, by the core's rule. */
    private fun dirty(saved: JsonElement, draft: JsonElement, isNew: Boolean, view: RecipeEditorView): Boolean {
        if (isNew) return hasContent(view) || runCatching { coreDirty(saved, draft) }.getOrDefault(true)
        return runCatching { coreDirty(saved, draft) }.getOrDefault(true)
    }

    private fun coreDirty(saved: JsonElement, draft: JsonElement): Boolean {
        val input = buildJsonObject { put("saved", saved); put("draft", draft) }
        val out = CoreJson.parseToJsonElement(core("recipe_dirty", input.toString())).jsonObject
        return (out["dirty"] as? JsonPrimitive)?.content != "false"
    }

    private fun hasContent(view: RecipeEditorView): Boolean = view.steps.isNotEmpty() || view.brew != null || view.name.isNotBlank()

    companion object {
        /** A recipe with nothing in it yet; the core fills the rest on its first op. */
        fun blank(id: String, now: Long): JsonObject = buildJsonObject {
            put("v", 1)
            put("id", id)
            put("name", "")
            put("steps", kotlinx.serialization.json.JsonArray(emptyList()))
            put("createdAt", now)
            put("updatedAt", now)
        }
    }
}
