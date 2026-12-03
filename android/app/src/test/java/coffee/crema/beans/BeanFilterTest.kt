package coffee.crema.beans

import coffee.crema.core.Bean
import coffee.crema.core.BeanSort
import coffee.crema.core.BeanStatusFilter
import coffee.crema.core.Roaster
import coffee.crema.core.SortKeyList
import coffee.crema.core.SortKeyOption
import coffee.crema.core.SearchHit
import coffee.crema.ui.BeansViewState
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The Android side of the bag list (geota/crema#124, #622) and the roaster
 * directory (#633).
 *
 * Which bags pass the facets, their order, and every chip count are decided by
 * the core (`de1_domain::library_view` / `bean_filter`, pinned by the shared
 * conformance vectors that `ConformanceTest` replays over the FFI). These
 * tests pin what the shell owns: that the chip state composes instead of one
 * chip replacing another (the #124 bug — Archived and Light were one
 * single-select value), that the composed selection, the sort and the search
 * reach the core intact, that the core's answer lands on the right chips and
 * rows, and that an old saved sort opens as the default.
 */
class BeanFilterTest {

    private fun bean(
        id: String,
        roaster: String? = null,
        archived: Boolean = false,
        favourite: Boolean = false,
        level: Int? = null,
    ) = Bean(
        id = id,
        name = id,
        metadata = JsonNull,
        createdAt = 0L,
        updatedAt = 0L,
        roasterId = roaster,
        archivedAt = if (archived) 1L else null,
        favourite = favourite,
        roastLevel = level?.toUByte(),
    )

    private val beans = listOf(
        bean("a-live", "r:a", level = 2),
        bean("a-archived", "r:a", archived = true, favourite = true, level = 2),
        bean("b-live", "r:b", level = 8),
        bean("b-archived", "r:b", archived = true, level = 8),
    )

    /** A fake core that records the query it was sent and returns [result]. */
    private class RecordingCore(private val result: String) : (String) -> String {
        var query: kotlinx.serialization.json.JsonObject? = null
        override fun invoke(inputJson: String): String {
            query = Json.parseToJsonElement(inputJson).jsonObject["query"]!!.jsonObject
            return result
        }
    }

    private val order = BeanOrder(sort = "roastLevel", descending = true, activeId = "a-live", nowMs = 42L)

    private val sampleResult = """
        {"ids":["a-archived"],
         "statusCounts":{"all":1,"active":1,"frozen":0,"favourite":0,"archived":1},
         "roastCounts":{"light":1,"medium":0,"dark":1},
         "tagCounts":[{"tag":"washed","count":1}],
         "archivedHidden":0,"showingArchived":true}
    """.trimIndent()

    @Test
    fun `archived and a roast band are separate chips that compose`() {
        val s = BeansViewState()
        s.selectStatus("archived")
        s.selectRoast("light")
        assertEquals("archived", s.status)
        assertEquals("light", s.roast)
        // Picking a roast first and then Archived keeps the roast, too.
        val t = BeansViewState()
        t.selectRoast("dark")
        t.selectStatus("archived")
        assertEquals("dark", t.roast)
        assertEquals("archived", t.status)
        // Re-tapping clears just that axis.
        t.selectRoast("dark")
        assertNull(t.roast)
        assertEquals("archived", t.status)
        t.selectStatus("archived")
        assertEquals("all", t.status)
    }

    @Test
    fun `phone chip ids address every axis independently`() {
        val s = BeansViewState()
        s.onChip("s:archived")
        s.onChip("r:medium")
        s.onChip("t:washed")
        assertTrue(s.isChipSelected("s:archived"))
        assertTrue(s.isChipSelected("r:medium"))
        assertTrue(s.isChipSelected("t:washed"))
        assertFalse(s.isChipSelected("s:all"))
        s.onChip("x:include-archived")
        assertTrue(s.isChipSelected("x:include-archived"))
        assertTrue(s.hasFilters)
        s.onChip("x:clear")
        assertFalse(s.hasFilters)
        assertTrue(s.isChipSelected("s:all"))
    }

    @Test
    fun `archived plus roast plus search plus the sort all reach the core query`() {
        val s = BeansViewState(status = "archived", roast = "light", tags = setOf("washed"))
        val core = RecordingCore(sampleResult)
        val hits = SearchResults.of(listOf(SearchHit("a-archived", 1.5f, emptyList())))
        val result = beanListView(beans, s.facets(scopeId = null), order, hits, core)
        val q = core.query!!
        val f = q["filter"]!!.jsonObject
        assertEquals("archived", f["status"]!!.jsonPrimitive.content)
        assertEquals("light", f["roast"]!!.jsonPrimitive.content)
        assertEquals(listOf("washed"), f["tags"]!!.jsonArray.map { it.jsonPrimitive.content })
        assertTrue(f["matchIds"] == null || f["matchIds"] is JsonNull)
        assertFalse(f["includeArchived"]!!.jsonPrimitive.boolean)
        val hit = q["hits"]!!.jsonArray.single().jsonObject
        assertEquals("a-archived", hit["id"]!!.jsonPrimitive.content)
        assertEquals(1.5, hit["score"]!!.jsonPrimitive.content.toDouble(), 0.0)
        assertEquals("roastLevel", q["sort"]!!.jsonPrimitive.content)
        assertTrue(q["descending"]!!.jsonPrimitive.boolean)
        assertEquals("a-live", q["activeId"]!!.jsonPrimitive.content)
        assertEquals("42", q["nowMs"]!!.jsonPrimitive.content)
        assertEquals(listOf("a-archived"), result.ids)
    }

    @Test
    fun `no query sends no hits, and include-archived is sent`() {
        val core = RecordingCore(sampleResult)
        beanListView(beans, BeanFacets(includeArchived = true, roasterId = "r:a"), order, SearchResults.INACTIVE, core)
        val q = core.query!!
        assertTrue(q["hits"] == null || q["hits"] is JsonNull)
        assertTrue(q["filter"]!!.jsonObject["includeArchived"]!!.jsonPrimitive.boolean)
        assertEquals("r:a", q["filter"]!!.jsonObject["roasterId"]!!.jsonPrimitive.content)
    }

    @Test
    fun `the rows come back in the core's order`() {
        assertEquals(listOf("b-live", "a-live"), beansInOrder(beans, listOf("b-live", "gone", "a-live")).map { it.id })
    }

    @Test
    fun `the core's counts land on the matching chips`() {
        val result = beanListView(beans, BeanFacets(), order, SearchResults.INACTIVE, RecordingCore(sampleResult))
        val counts = result.chipCounts()
        assertEquals(1, counts["archived"])
        assertEquals(1, counts["light"])
        assertEquals(1, counts["dark"])
        assertEquals(0, counts["medium"])
        assertEquals("washed", result.tagCounts.single().tag)
        assertTrue(result.showingArchived)
    }

    @Test
    fun `a failing core call shows the whole library rather than nothing`() {
        val result = beanListView(beans, BeanFacets(status = "archived"), order, SearchResults.INACTIVE) { error("ffi") }
        assertEquals(beans.map { it.id }, result.ids)
    }

    @Test
    fun `status and sort strings map onto the core enums`() {
        assertEquals(BeanStatusFilter.Archived, BeanFacets(status = "archived").toCoreFilter().status)
        assertEquals(BeanStatusFilter.All, BeanFacets(status = "bogus").toCoreFilter().status)
        assertEquals(BeanSort.RoastLevel, beanListQuery(BeanFacets(), order, SearchResults.INACTIVE).sort)
        assertEquals(BeanSort.Freshest, beanListQuery(BeanFacets(), order.copy(sort = "roast"), SearchResults.INACTIVE).sort)
    }

    @Test
    fun `a sort saved before the core owned it opens as the default`() {
        val keys = SortKeyList(
            keys = listOf(SortKeyOption("freshest", "Freshest", "clock"), SortKeyOption("roastLevel", "Roast level", "fire")),
            defaultKey = "freshest",
            defaultDescending = false,
        )
        // Android's old "roast" was roast level; it resets, direction too.
        assertEquals("freshest" to false, keys.savedSort("roast", true))
        assertEquals("roastLevel" to true, keys.savedSort("roastLevel", true))
        assertEquals(listOf("Freshest", "Roast level"), keys.controlKeys().map { it.label })
    }

    @Test
    fun `the roaster directory sends its selections and resolves the rows`() {
        val roasters = listOf(roaster("r:a"), roaster("r:b"))
        var sent: kotlinx.serialization.json.JsonObject? = null
        val view = roasterListView(
            roasters,
            beans,
            RoasterSelections(sort = "name", descending = false, region = "Japan", showDuplicates = true),
            SearchResults.INACTIVE,
        ) { input ->
            sent = Json.parseToJsonElement(input).jsonObject["query"]!!.jsonObject
            """{"rows":[{"id":"r:b","bagCount":1,"archivedCount":1},{"id":"gone","bagCount":0,"archivedCount":0}],"regions":["Japan"]}"""
        }
        assertEquals("name", sent!!["sort"]!!.jsonPrimitive.content)
        assertEquals("Japan", sent!!["region"]!!.jsonPrimitive.content)
        assertTrue(sent!!["showDuplicates"]!!.jsonPrimitive.boolean)
        val rows = view.resolve(roasters)
        assertEquals(listOf("r:b"), rows.map { it.roaster.id })
        assertEquals("1 bag · 1 archived", roasterBagCountLabel(rows.single()))
        assertEquals(listOf("Japan"), view.regions)
        // A failing call lists every roaster rather than none.
        val fallback = roasterListView(roasters, beans, RoasterSelections("bagCount", true, null, false), SearchResults.INACTIVE) { error("ffi") }
        assertEquals(listOf("r:a", "r:b"), fallback.resolve(roasters).map { it.roaster.id })
    }

    @Test
    fun `re-tapping the selected region clears it`() {
        assertEquals("Japan", toggleRegion(null, "Japan"))
        assertNull(toggleRegion("Japan", "Japan"))
        assertEquals("Peru", toggleRegion("Japan", "Peru"))
    }

    @Test
    fun `include archived only applies where it changes the list`() {
        assertTrue(includeArchivedApplies(BeanFacets(status = "all")))
        assertTrue(includeArchivedApplies(BeanFacets(status = "favourite")))
        assertFalse(includeArchivedApplies(BeanFacets(status = "archived")))
        assertFalse(includeArchivedApplies(BeanFacets(status = "active")))
        assertFalse(includeArchivedApplies(BeanFacets(status = "all", roasterId = "r:a")))
    }

    @Test
    fun `opening a shelf starts unfiltered`() {
        val s = BeansViewState(status = "archived", roast = "dark", includeArchived = true)
        s.openShelf("r:a")
        assertEquals("all", s.status)
        assertNull(s.roast)
        assertFalse(s.includeArchived)
        assertEquals("r:a", s.facets(s.roasterScopeId).roasterId)
    }

    @Test
    fun `the saver round-trips every axis and splits a legacy roast facet`() {
        val scope = androidx.compose.runtime.saveable.SaverScope { true }
        val s = BeansViewState(status = "archived", roast = "light", tags = setOf("a", "b"), includeArchived = true)
        val saved = with(BeansViewState.Saver) { scope.save(s) }!!
        val back = BeansViewState.Saver.restore(saved)!!
        assertEquals("archived", back.status)
        assertEquals("light", back.roast)
        assertEquals(setOf("a", "b"), back.tags)
        assertTrue(back.includeArchived)
        // A pre-#124 saved state held one facet, possibly a roast band.
        val legacy = BeansViewState.Saver.restore(listOf("bags", "medium", null, null, "false", ""))!!
        assertEquals("all", legacy.status)
        assertEquals("medium", legacy.roast)
    }

    @Test
    fun `roaster card label counts live bags and hints at archived ones`() {
        assertEquals("2 bags · 1 archived", roasterBagCountLabel(RoasterRow(roaster("r:a"), 2, 1)))
        assertEquals("1 bag", roasterBagCountLabel(RoasterRow(roaster("r:c"), 1, 0)))
    }

    private fun roaster(id: String) = Roaster(id = id, name = id, notes = "", metadata = JsonNull, createdAt = 0L, updatedAt = 0L)
}
