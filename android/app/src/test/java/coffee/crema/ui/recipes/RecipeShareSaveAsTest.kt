package coffee.crema.ui.recipes

import coffee.crema.core.newProfileId
import coffee.crema.core.newRecipeId
import coffee.crema.core.recipeCall
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * Save as recipe and the share file (R11) through the real core: the
 * Includes rows and their default ticks, the recipe built from the ticks,
 * and a share file that imports back as the same recipe.
 */
class RecipeShareSaveAsTest {
    private val core: (String, String) -> String = ::recipeCall

    @Test
    fun `a shot offers its Shot step ticked, and the recipe is built from the ticks`() {
        val shot = Json.parseToJsonElement(
            """{"id":"shot:1","completedAt":1700000000000,"profileId":"p-1","profileName":"Sample profile",""" +
                """"metadata":{"dose":18.0},"yieldTarget":36.0}""",
        ).jsonObject
        val plan = RecipeSaveAs.plan(core, SaveAsSource.Shot(shot)).getOrThrow()
        assertEquals(listOf(SaveAsRow("Shot", null, true)), plan.rows)

        val doc = Json.parseToJsonElement(RecipeSaveAs.build(core, plan, listOf(true), newRecipeId(), 5).getOrThrow()).jsonObject
        val step = doc["steps"]!!.jsonArray.single().jsonObject
        assertEquals("shot", step["kind"]!!.jsonPrimitive.content)
        assertEquals("p-1", step["profile"]!!.jsonObject["id"]!!.jsonPrimitive.content)
        // The editor opens what the plan built.
        val edits = editsOver()
        assertTrue(edits.openUnsaved(RecipeDocOwner.HISTORY, doc.toString()), "the built recipe opens in the editor")
        // One tick per row, or the core says no.
        assertTrue(RecipeSaveAs.build(core, plan, emptyList(), newRecipeId(), 5).isFailure)
    }

    @Test
    fun `a hand brew offers a row per stage, named from its kind`() {
        val brew = Json.parseToJsonElement(
            """{"id":"shot:h","completedAt":1700000000000,"brewMethod":"v60","brewTempTarget":94.0,""" +
                """"metadata":{"dose":15.0,"waterG":250.0},"brewSeries":{"samples":[{"elapsedMs":0,"weightG":0.0},""" +
                """{"elapsedMs":30000,"weightG":50.4},{"elapsedMs":45000,"weightG":50.6},{"elapsedMs":90000,"weightG":251.0}],""" +
                """"stageMarks":[{"elapsedMs":0,"stepIndex":0,"targetWaterG":50.0},{"elapsedMs":30000,"stepIndex":1},""" +
                """{"elapsedMs":45000,"stepIndex":2,"targetWaterG":250.0}]}}""",
        ).jsonObject
        val plan = RecipeSaveAs.plan(core, SaveAsSource.HandBrew(brew)).getOrThrow()
        assertEquals(listOf("Pour", "Wait", "Pour"), plan.rows.map { it.label })
        assertTrue(plan.rows.all { it.defaultTicked })

        // Its brew's water (a YieldTarget, tagged `mode` by the core) reads and edits.
        val doc = RecipeSaveAs.build(core, plan, plan.rows.map { it.defaultTicked }, newRecipeId(), 5).getOrThrow()
        val edits = editsOver()
        assertTrue(edits.openUnsaved(RecipeDocOwner.HISTORY, doc))
        assertEquals(coffee.crema.core.YieldTarget.Grams(250f), edits.state.value!!.view.brew!!.water)
        assertTrue(
            edits.apply(
                coffee.crema.core.RecipeEditOp.SetBrew(
                    coffee.crema.core.RecipeEditOpSetBrewInner(
                        coffee.crema.core.BrewChange.Water(coffee.crema.core.BrewChangeWaterInner(coffee.crema.core.YieldTarget.Ratio(16f))),
                    ),
                ),
            ),
        )
        assertEquals(coffee.crema.core.YieldTarget.Ratio(16f), edits.state.value!!.view.brew!!.water)
    }

    private fun editsOver() = RecipeDocEdits(
        core = core,
        facts = { coffee.crema.core.RecipeFacts() },
        units = { coffee.crema.core.ViewUnits(weight = "g", temp = "C") },
        docOf = { null }, putDoc = { true }, remove = { true }, newId = { newRecipeId() }, clock = { 1L },
    )

    @Test
    fun `row offsets read as minutes before or after`() {
        assertEquals("2:59 after", RecipeSaveAs.offsetText(179))
        assertEquals("1:00 before", RecipeSaveAs.offsetText(-60))
        assertEquals("Hot water", RecipeSaveAs.kindLabel("water"))
    }

    @Test
    fun `a shared recipe previews and imports back as the same recipe`() {
        val id = newRecipeId()
        val doc = """{"v":1,"id":"$id","name":"Sample share","brew":{"method":"v60","doseG":15.0,"water":{"mode":"grams","value":250.0}},""" +
            """"steps":[{"id":"s_a","kind":"pour","group":"hand","target":{"mode":"total","g":250.0,"on":"cupScale"},"advance":"auto"}],""" +
            """"createdAt":1,"updatedAt":2}"""
        val sharing = RecipeShare.formats(core, Json.parseToJsonElement(doc).jsonObject, emptyList())!!
        assertEquals(listOf(true, false, false), sharing.sheet.formats.map { it.file != null }, "a hand brew has only Crema's file")
        val export = sharing.sheet.formats.first().file!!
        assertTrue(export.fileName.endsWith(".crema-recipe.json"), export.fileName)

        val preview = RecipeShare.preview(core, export.text, recipeNames = emptyList(), recipeIds = emptyList(), profilesJson = emptyList()).getOrThrow()
        assertEquals("Sample share", preview.name)
        assertFalse(preview.needsNewerCrema)

        val result = RecipeShare.apply(core, preview, newRecipeId(), List(preview.profileCount) { newProfileId() }, 9).getOrThrow()
        val back = Json.parseToJsonElement(result.recipes.single()).jsonObject
        assertEquals("Sample share", back["name"]!!.jsonPrimitive.content)
        assertEquals("pour", back["steps"]!!.jsonArray.single().jsonObject["kind"]!!.jsonPrimitive.content)
        assertTrue(result.profiles.isEmpty())
    }

    @Test
    fun `a recipe with two profiles brings both, and says which step is skipped`() {
        val profiles = listOf("a", "b").map { Json.parseToJsonElement(customProfile(it)) }
        val embedded = profiles.joinToString(",") { """{"id":${it.jsonObject["title"]},"profile":$it}""" }
        val shots = listOf("a", "b").joinToString(",") { """{"kind":"shot","profile":{"type":"profile","id":"$it","name":"$it"}}""" }
        val text = """{"format":"crema.recipe","version":1,"refs":{},"profiles":[$embedded],""" +
            """"recipe":{"v":1,"id":"recipe:x","name":"Two shots","steps":[$shots,{"kind":"flush","label":"Flush"}]}}"""
        val preview = RecipeShare.preview(core, text, emptyList(), emptyList(), emptyList()).getOrThrow()
        assertEquals(2, preview.profileCount)
        assertEquals(
            coffee.crema.core.ImportRow(
                coffee.crema.core.ImportRowKind.Info, "Step 3", "Flush · from a newer Crema", "kept as it is, skipped when run here",
            ),
            preview.rows.last(),
        )
        val ids = List(preview.profileCount) { newProfileId() }
        val result = RecipeShare.apply(core, preview, newRecipeId(), ids, 9).getOrThrow()
        assertEquals(ids, result.profiles.map { Json.parseToJsonElement(it).jsonObject["id"]!!.jsonPrimitive.content })
    }

    /** A community v2 profile, as a share file embeds it. */
    private fun customProfile(title: String) =
        """{"version":"2","title":"$title","notes":"","author":"","beverage_type":"espresso","target_volume":0,"target_weight":36,""" +
            """"target_volume_count_start":0,"tank_temperature":0,"steps":[{"name":"Pull","temperature":92,"sensor":"coffee",""" +
            """"pump":"pressure","transition":"fast","pressure":9,"seconds":25,"volume":0}]}"""

    @Test
    fun `a file past the cap is read one byte further and refused as too large`() {
        var read = 0L
        val endless = object : java.io.InputStream() {
            override fun read(): Int = ' '.code.also { read++ }
            override fun read(b: ByteArray, off: Int, len: Int): Int {
                // As a content provider does: a piece at a time.
                val n = minOf(len, 8192)
                b.fill(' '.code.toByte(), off, off + n)
                read += n
                return n
            }
        }
        val text = RecipeShare.readFile(core, endless)
        assertEquals(1024L * 1024 + 1, read)
        val refused = RecipeShare.preview(core, text, emptyList(), emptyList(), emptyList()).exceptionOrNull()
        assertTrue(refused!!.message!!.contains("This file is too large to be a recipe"), refused.message)
        assertEquals("{\"é\":1}", RecipeShare.readFile(core, "{\"é\":1}".byteInputStream()))
    }

    /** What an import matches and what the editor calls an open bag: never a finished or deleted one. */
    @Test
    fun `the open coffees are each coffee once, with its open bags`() {
        fun bag(id: String, name: String, archived: Long? = null) = coffee.crema.core.Bean(
            id = id, name = name, roasterId = "r", archivedAt = archived, metadata = kotlinx.serialization.json.JsonNull, createdAt = 0L, updatedAt = 0L,
        )
        val roaster = coffee.crema.core.Roaster(id = "r", name = "Example Roaster", notes = "", metadata = kotlinx.serialization.json.JsonNull, createdAt = 0L, updatedAt = 0L)
        val s = coffee.crema.ui.MainUiState(
            beans = coffee.crema.ui.beanViewOf(listOf(bag("1", "Example coffee"), bag("2", "Example  Coffee"), bag("3", "Finished", archived = 5L))),
            roasters = coffee.crema.ui.roasterViewOf(listOf(roaster)),
        )
        assertEquals(listOf(ImportCoffee("example roaster|example coffee", "Example coffee", "Example Roaster", listOf("1", "2"))), openCoffees(s))
    }

    @Test
    fun `a file that isn't a recipe fails the preview with the core's reason`() {
        assertTrue(RecipeShare.preview(core, "not a recipe", emptyList(), emptyList(), emptyList()).isFailure)
    }
}
