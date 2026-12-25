package coffee.crema.ui.recipes

import coffee.crema.brew.RecipeLibraryStore
import coffee.crema.core.DeviceRole
import coffee.crema.core.RecipeDeviceFacts
import coffee.crema.core.RecipeEditOp
import coffee.crema.core.RecipeEditOpAddStepInner
import coffee.crema.core.RecipeEditOpRemoveStepInner
import coffee.crema.core.RecipeEditOpSetNameInner
import coffee.crema.core.RecipeFacts
import coffee.crema.core.RecipeLibraryFacts
import coffee.crema.core.ShotProfile
import coffee.crema.core.StepKindName
import coffee.crema.core.TemplateCtx
import coffee.crema.core.ViewUnits
import coffee.crema.core.newRecipeId
import coffee.crema.core.recipeCall
import coffee.crema.persist.KeptAsideNotices
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SaveFloor
import coffee.crema.persist.Stores
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The step editor's draft (R11) over the real core and the real library
 * store: every change is a core op, dirtiness is the core's, a removal can
 * be undone, Save writes the whole document, and a recipe today's screens
 * can't show as a `BrewRecipe` still reaches the Library.
 */
class RecipeDocEditsTest {
    @get:Rule val tmp = TemporaryFolder()

    private var now = 1_800_000_000_000
    private val clock: () -> Long = { now++ }

    @Before fun reset() {
        SafeFile.resetForTest()
        Stores.resetForTest()
        SaveFloor.resetForTest()
        KeptAsideNotices.drain()
    }

    @After fun cleanup() {
        SafeFile.resetForTest()
        Stores.resetForTest()
        SaveFloor.resetForTest()
    }

    private val facts = RecipeFacts(
        library = RecipeLibraryFacts(profileIds = listOf(PROFILE), openCoffeeKeys = emptyList(), grinderIds = emptyList(), grinderModels = emptyList()),
        device = RecipeDeviceFacts(scales = listOf(DeviceRole.CupScale), steamCalibrated = false),
    )

    private fun <T> withEdits(block: suspend CoroutineScope.(RecipeDocEdits, RecipeLibraryStore) -> T): T = runBlocking {
        val store = RecipeLibraryStore(tmp.root, this, core = ::recipeCall, clock = clock)
        store.load()
        val edits = RecipeDocEdits(
            core = ::recipeCall,
            facts = { facts },
            units = { ViewUnits(weight = "g", temp = "C") },
            docOf = store::docJson,
            putDoc = store::putDoc,
            remove = store::remove,
            newId = { newRecipeId() },
            clock = clock,
        )
        block(edits, store).also { store.awaitWrites() }
    }

    private fun addShot(edits: RecipeDocEdits) = edits.apply(
        RecipeEditOp.AddStep(RecipeEditOpAddStepInner(kind = StepKindName.Shot, profile = ShotProfile(PROFILE, "Sample profile", false))),
    )

    /** #856: only a drink with a Shot needs a profile; a hot chocolate opens with none in the library. */
    @Test
    fun `a drink opens from its template, and only one with a shot needs a profile`() = withEdits { edits, _ ->
        val none = TemplateCtx(bagProfileLink = false)
        for (drink in edits.templates()) {
            val shot = StepKindName.Shot.string in drink.kinds
            assertEquals(!shot, edits.openTemplate(RecipeDocOwner.PROFILES, drink.slug, none), drink.slug)
            if (!shot) assertEquals(drink.name, edits.state.value!!.view.name)
        }
        assertTrue(edits.openTemplate(RecipeDocOwner.PROFILES, "latte", none.copy(currentProfile = ShotProfile(PROFILE, "Sample profile", false))))
        assertEquals(listOf(StepKindName.Shot, StepKindName.Steam), edits.state.value!!.view.steps.map { it.kind })
        assertTrue(edits.state.value!!.isNew && edits.state.value!!.dirty)
    }

    @Test
    fun `a method starts a hand brew with one pour`() = withEdits { edits, _ ->
        assertTrue(edits.openByHand(RecipeDocOwner.PROFILES, "v60"))
        val view = edits.state.value!!.view
        assertEquals("v60", view.brew?.method)
        assertEquals(listOf(StepKindName.Pour), view.steps.map { it.kind })
    }

    @Test
    fun `a new recipe is clean until it holds something, then each op is the core's`() = withEdits { edits, _ ->
        assertTrue(edits.openNew(RecipeDocOwner.PROFILES))
        val blank = edits.state.value!!
        assertTrue(blank.isNew)
        assertFalse(blank.dirty, "nothing in it yet")
        assertTrue(blank.view.steps.isEmpty())

        assertTrue(addShot(edits))
        val one = edits.state.value!!
        assertEquals(1, one.view.steps.size)
        assertTrue(one.dirty)
        assertNull(one.undo, "only a removal keeps an undo")

        assertTrue(edits.apply(RecipeEditOp.SetName(RecipeEditOpSetNameInner("Sample recipe"))))
        assertEquals("Sample recipe", edits.state.value!!.view.name)
    }

    @Test
    fun `a removed step comes back with Undo, and its open sheet closes`() = withEdits { edits, _ ->
        edits.openNew(RecipeDocOwner.PROFILES)
        addShot(edits)
        val step = edits.state.value!!.view.steps.single().id
        edits.openSheet(step)
        assertTrue(edits.apply(RecipeEditOp.RemoveStep(RecipeEditOpRemoveStepInner(step))))
        val removed = edits.state.value!!
        assertTrue(removed.view.steps.isEmpty())
        assertNull(removed.sheet, "the sheet goes with its step")
        assertNotNull(removed.undo)

        assertTrue(edits.undo())
        val back = edits.state.value!!
        assertEquals(listOf(step), back.view.steps.map { it.id })
        assertNull(back.undo, "an undo is spent")
    }

    @Test
    fun `a refused op changes nothing and says why`() = withEdits { edits, _ ->
        edits.openNew(RecipeDocOwner.PROFILES)
        assertFalse(edits.apply(RecipeEditOp.RemoveStep(RecipeEditOpRemoveStepInner("s_missing"))))
        val d = edits.state.value!!
        assertNotNull(d.refused)
        // The core may fill the document's defaults; its content is the same.
        assertTrue(d.view.steps.isEmpty())
        assertFalse(d.dirty)
    }

    @Test
    fun `Save writes the recipe whole, and one with a machine step is listed as doc-only`() = withEdits { edits, store ->
        edits.openNew(RecipeDocOwner.PROFILES)
        addShot(edits)
        edits.apply(RecipeEditOp.SetName(RecipeEditOpSetNameInner("Sample shot recipe")))
        val id = assertNotNull(edits.save())
        assertNull(edits.state.value, "Save closes the editor")

        // No BrewRecipe can hold a Shot step: the Library lists it from docOnly.
        assertEquals(listOf(id), store.docOnly().map { it.id })
        assertEquals("Sample shot recipe", store.docOnly().single().name)

        // Opened again it is clean; an edit makes it dirty, putting it back clean again.
        assertTrue(edits.open(RecipeDocOwner.PROFILES, id))
        assertFalse(edits.state.value!!.dirty)
        edits.apply(RecipeEditOp.SetName(RecipeEditOpSetNameInner("Renamed")))
        assertTrue(edits.state.value!!.dirty)
        edits.apply(RecipeEditOp.SetName(RecipeEditOpSetNameInner("Sample shot recipe")))
        assertFalse(edits.state.value!!.dirty, "the core compares content, not history")
    }

    @Test
    fun `Delete tombstones a stored recipe and drops it from the Library`() = withEdits { edits, store ->
        edits.openNew(RecipeDocOwner.PROFILES)
        addShot(edits)
        val id = assertNotNull(edits.save())
        assertTrue(edits.open(RecipeDocOwner.PROFILES, id))
        assertTrue(edits.delete())
        assertNull(edits.state.value)
        assertTrue(store.docOnly().isEmpty())
    }

    @Test
    fun `the store refuses a built-in's id and a row this build can't read`() = withEdits { _, store ->
        assertFalse(store.putDoc(buildJsonObject { put("v", 1); put("id", "builtin:hoffmann-1-cup-v60"); put("name", "x") }.toString()))
        assertFalse(store.putDoc("""{"name":"no id"}"""))
        assertFalse(store.putDoc("not json"))
        // A newer Crema's row stays as it is.
        val future = """{"v":99,"id":"recipe:future","name":"From a newer Crema","updatedAt":5}"""
        assertTrue(store.putDoc(future), "a new id is appended as given")
        assertFalse(store.putDoc("""{"v":1,"id":"recipe:future","name":"Overwritten","steps":[]}"""))
    }

    @Test
    fun `an imported recipe is stored as it is, and Save as recipe opens unsaved`() = withEdits { edits, store ->
        val id = newRecipeId()
        val doc = buildJsonObject {
            put("v", 1); put("id", id); put("name", "Imported sample")
            put("steps", Json.parseToJsonElement("""[{"id":"s_a","kind":"shot","profile":{"type":"profile","id":"$PROFILE","name":"Sample profile"}}]"""))
            put("createdAt", 1); put("updatedAt", 2)
        }.toString()
        assertEquals(id, edits.store(doc))
        assertEquals(listOf(id), store.docOnly().map { it.id })

        val other = (Json.parseToJsonElement(doc).jsonObject + ("id" to JsonPrimitive(newRecipeId()))).let(::JsonObject)
        assertTrue(edits.openUnsaved(RecipeDocOwner.HISTORY, other.toString()))
        val d = edits.state.value!!
        assertTrue(d.isNew && d.dirty, "a recipe made elsewhere asks before it's dropped")
        assertEquals(RecipeDocOwner.HISTORY, d.owner)
        assertEquals("Imported sample", d.view.name)
        assertEquals(other["id"]!!.jsonPrimitive.content, d.id)
    }

    private companion object {
        const val PROFILE = "p-sample"
    }
}
