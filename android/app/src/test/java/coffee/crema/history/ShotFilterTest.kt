package coffee.crema.history

import coffee.crema.core.ShotBean
import coffee.crema.ui.components.personSuggestions
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/**
 * History search + "same coffee" bean filter + person suggestions (dye2 audit
 * #1, #8, #9). Pure JVM; mirrors the web `search.vitest.ts`. From #310 P4a the
 * screens filter [ShotRow]s, so every filter here runs over rows, and must give
 * what it gives over whole shots.
 */
class ShotFilterTest {
    private fun shot(
        id: String,
        bean: ShotBean? = null,
        at: Long = 1_700_000_000_000,
        barista: String? = null,
        drinker: String? = null,
    ) = StoredShot(
        id = id, completedAtMs = at, durationMs = 27_000, profileName = "Adaptive v3",
        bean = bean, barista = barista, drinker = drinker,
    )

    private fun bean(id: String, name: String, roaster: String?, grinder: String? = null) =
        ShotBean(beanId = id, name = name, roasterName = roaster, grinder = grinder)

    /** The ids the screens list: over rows, checked against whole shots. */
    private fun filter(history: List<StoredShot>, query: String = "", beanFilter: String? = null): List<String> {
        val rows = filterAndSortShots(history.rows(), query, "all", null, "date", true, 0L, beanFilter).map { it.id }
        assertEquals(filterAndSortShots(history, query, "all", null, "date", true, 0L, beanFilter).map { it.id }, rows, "rows filter as shots do")
        return rows
    }

    @Test
    fun `the Pinned chip keeps only pinned shots`() {
        val shots = listOf(shot("a"), shot("b").copy(pinned = true), shot("c"))
        val pinned = filterAndSortShots(shots.rows(), "", "all", null, "date", true, 0L, pinnedOnly = true)
        assertEquals(listOf("b"), pinned.map { it.id })
        assertEquals(3, filterAndSortShots(shots, "", "all", null, "date", true, 0L).size)
    }

    @Test
    fun `the History chips split shots, hand brews and recipe rows as the index does`() {
        val run = kotlinx.serialization.json.buildJsonObject { put("runId", kotlinx.serialization.json.JsonPrimitive("run:1")) }
        val shots = listOf(
            shot("plain"),
            shot("in-run").copy(run = run),
            shot("log").copy(brewMethod = "pourover"),
            shot("guided").copy(brewMethod = "pourover", recipeName = "Morning V60"),
            shot("run-only").copy(run = run, runOnly = true),
            shot("blank-ref").copy(run = kotlinx.serialization.json.buildJsonObject { put("runId", kotlinx.serialization.json.JsonPrimitive(" ")) }),
        )
        fun ids(chip: coffee.crema.core.HistoryChip) =
            filterAndSortShots(shots.rows(), "", "all", null, "date", true, 0L, chip = chip).map { it.id }.sorted()
        assertEquals(shots.map { it.id }.sorted(), ids(coffee.crema.core.HistoryChip.ALL))
        assertEquals(listOf("blank-ref", "in-run", "plain"), ids(coffee.crema.core.HistoryChip.SHOTS))
        assertEquals(listOf("guided", "in-run", "run-only"), ids(coffee.crema.core.HistoryChip.RECIPES))
    }

    private val noLive = coffee.crema.core.HistoryLive(beans = emptyList(), methods = emptyList())
    private fun hits(rows: List<StoredShot>, q: String, live: coffee.crema.core.HistoryLive = noLive) =
        historySearch(rows.rows(), q, live)

    @Test
    fun `search reaches the bean, roaster, grinder and people (the core rule, #644)`() {
        val s = shot("a", bean("b1", "Kenya AA", "Sey", grinder = "Niche Zero"), barista = "Ana", drinker = "Ben")
        for (q in listOf("kenya", "SEY", "niche", "ana", " ben ", "adaptive")) {
            assertEquals(setOf("a"), hits(listOf(s), q), q)
        }
        assertEquals(emptySet(), hits(listOf(s), "ethiopia"))
    }

    @Test
    fun `search under 3 characters is no search`() {
        val s = shot("a", bean("b1", "Kenya AA", "Sey"))
        assertEquals(null, hits(listOf(s), "ke"))
        assertEquals(null, hits(listOf(s), "  "))
        assertEquals(2, filter(listOf(s, shot("b")), "ke").size, "a short search filters nothing")
    }

    @Test
    fun `search folds accents and reaches the effective tags`() {
        val cafe = shot("a", bean("b1", "Café Kenya", "Sey"))
        val tagged = shot("b").copy(tags = listOf("Dial-in"))
        val live = coffee.crema.core.HistoryLive(
            beans = listOf(coffee.crema.core.HistoryLiveBean(beanId = "b1", name = "Café Kenya", roaster = "Sey", tags = listOf("Floral"))),
            methods = emptyList(),
        )
        assertEquals(setOf("a"), hits(listOf(cafe, tagged), "cafe", live))
        assertEquals(setOf("b"), hits(listOf(cafe, tagged), "dial", live))
        assertEquals(setOf("a"), hits(listOf(cafe, tagged), "floral", live), "the live bag's tags, with none of its own")
    }

    @Test
    fun `search reaches the shot's own grinder model, like the web (cohort review 06 #14)`() {
        val imported = shot("a").copy(grinderModel = "Niche Zero")
        assertEquals(setOf("a"), hits(listOf(imported, shot("b")), "niche"))
    }

    @Test
    fun `a coffee filter lists every bag of it, a bag filter only that bag`() {
        val history = listOf(
            shot("1", bean("bag-1", "Kenya AA", "Sey")),
            shot("2", bean("bag-2", "kenya  aa", "SEY")),
            shot("3", bean("bag-3", "Kenya AA", "Onyx")),
        )
        val key = COFFEE_FILTER_PREFIX + coffeeKey("Kenya AA", "Sey")
        assertEquals(listOf("1", "2"), filter(history, beanFilter = key).sorted())
        assertEquals(listOf("2"), filter(history, beanFilter = "bag-2"))
    }

    @Test
    fun `the live library wins, so a renamed bag stays with its coffee`() {
        val old = shot("1", bean("bag-1", "Kenia", "Sey"))
        val live: (String) -> Pair<String, String?>? = { if (it == "bag-1") "Kenya AA" to "Sey" else null }
        assertEquals(ShotCoffee("sey|kenya aa", "Kenya AA", "Sey"), shotCoffee(old, live))
        assertNull(shotCoffee(shot("2"), live))
        assertNull(coffeeKey(" ", "Sey"))
    }

    @Test
    fun `options list coffees by shot count, a deep-linked bag first, shared names disambiguated`() {
        val history = listOf(
            shot("1", bean("bag-1", "Kenya AA", "Sey")),
            shot("2", bean("bag-2", "Kenya AA", "Sey")),
            shot("3", bean("bag-3", "Kenya AA", "Onyx")),
        )
        val none: (String) -> Pair<String, String?>? = { null }
        val options = beanFilterOptions(history.rows(), none, current = null)
        assertEquals(listOf("Kenya AA · Sey", "Kenya AA · Onyx"), options.map { it.label })
        val scoped = beanFilterOptions(history, none, current = "bag-2")
        assertEquals(BeanFilterOption("bag-2", "This bag · Kenya AA"), scoped.first())
        assertEquals(3, scoped.size)
    }

    @Test
    fun `recent names are newest first and de-duplicated`() {
        val history = listOf(
            shot("1", at = 1, barista = "Ana"),
            shot("2", at = 3, barista = "ana "),
            shot("3", at = 2, barista = "Ben"),
            shot("4", at = 4, drinker = "Cy"),
        )
        assertEquals(listOf("ana", "Ben"), recentNames(history.rows(), "barista"))
        assertEquals(listOf("Cy"), recentNames(history, "drinker"))
        assertEquals(listOf("Ben"), personSuggestions(listOf("Ana", "Ben"), "b"))
        assertEquals(emptyList(), personSuggestions(listOf("Ana"), "ana"))
    }

    @Test
    fun `search and sorts over the design size's rows give the same list as over shots`() {
        // 5,000 rows (SPEC decision 1), the History screens' input off the main thread.
        val history = List(5_000) { i ->
            shot("s$i", bean("bag-${i % 7}", "Coffee ${i % 7}", "Roaster ${i % 3}"), at = 1_700_000_000_000 + i, barista = if (i % 5 == 0) "Ana" else null)
                .copy(rating = i % 6, yieldG = (i % 40).toFloat(), durationMs = 20_000L + i % 13 * 1_000)
        }
        val rows = history.rows()
        for (sort in listOf("date", "rating", "profile", "bean", "yield", "time")) {
            for (q in listOf("", "ana", "coffee 3", "roaster 2")) {
                val viaRows = filterAndSortShots(rows, q, "all", null, sort, true, 0L).map { it.id }
                assertEquals(filterAndSortShots(history, q, "all", null, sort, true, 0L).map { it.id }, viaRows, "$sort / $q")
            }
        }
        assertEquals(1_000, filter(history, "ana").size)
        assertEquals(150L, coffee.crema.ui.SEARCH_DEBOUNCE_MS, "both shells wait 150 ms (SPEC §5)")
    }
}
