package coffee.crema.beans

import coffee.crema.core.Bean
import coffee.crema.core.BeanFilterResult
import coffee.crema.core.BeanListQuery
import coffee.crema.core.BeanRoastCounts
import coffee.crema.core.BeanSort
import coffee.crema.core.BeanStatusCounts
import coffee.crema.core.ListKind
import coffee.crema.core.Roaster
import coffee.crema.core.RoasterListQuery
import coffee.crema.core.RoasterListRow
import coffee.crema.core.RoasterListView
import coffee.crema.core.RoasterSort
import coffee.crema.core.SortKeyList
import coffee.crema.core.SortKeysInput
import coffee.crema.ui.components.SortKey
import kotlinx.serialization.json.Json
import coffee.crema.core.beanListViewJson as coreBeanListView
import coffee.crema.core.listSortKeysJson as coreListSortKeys
import coffee.crema.core.roasterListViewJson as coreRoasterListView

/*
 * The bag list and the roaster directory as the core draws them
 * (`de1_domain::library_view`, #605 LV1, #622, #633), for the tablet
 * (BeansScreen) and the phone (PhoneBeansScreen).
 *
 * The screens hand their records and selections in and render what comes
 * back: which rows show, in what order, every chip count, each roaster's bag
 * counts, the region options, and the sort keys with their labels. Web calls
 * the same functions over wasm, and the shared conformance vectors pin their
 * answers on all three runners, so no layout sorts or counts on its own.
 */

private val viewJson = Json { ignoreUnknownKeys = true; encodeDefaults = true }

/** The bag list's sort ([sort] is a core key), the loaded bag and the clock. */
data class BeanOrder(
    val sort: String,
    val descending: Boolean,
    val activeId: String?,
    val nowMs: Long,
)

/** The core's query for the screen's selections + the current search. */
fun beanListQuery(facets: BeanFacets, order: BeanOrder, hits: SearchResults): BeanListQuery = BeanListQuery(
    filter = facets.toCoreFilter(),
    hits = hits.scoredIds(),
    sort = BeanSort.entries.firstOrNull { it.string == order.sort } ?: BeanSort.Freshest,
    descending = order.descending,
    activeId = order.activeId,
    nowMs = order.nowMs,
)

/** An empty result: no rows, zero counts. */
private fun emptyListResult(ids: List<String> = emptyList()) = BeanFilterResult(
    ids = ids,
    statusCounts = BeanStatusCounts(0u, 0u, 0u, 0u, 0u),
    roastCounts = BeanRoastCounts(0u, 0u, 0u),
    tagCounts = emptyList(),
    archivedHidden = 0u,
    showingArchived = false,
)

/**
 * The bag list: the ids to draw, in order, and every chip's count. [core] is
 * the FFI call (JSON in, JSON out), injectable so the plumbing is testable
 * without it. A failing call degrades to the whole library in store order
 * with zero counts — a list must never make the beans vanish.
 */
fun beanListView(
    beans: List<Bean>,
    facets: BeanFacets,
    order: BeanOrder,
    hits: SearchResults,
    core: (String) -> String = ::coreBeanListView,
): BeanFilterResult {
    if (beans.isEmpty()) return emptyListResult()
    return runCatching {
        val query = viewJson.encodeToString(BeanListQuery.serializer(), beanListQuery(facets, order, hits))
        viewJson.decodeFromString(BeanFilterResult.serializer(), core("""{"beans":${libraryBeansJson(beans)},"query":$query}"""))
    }.getOrElse { emptyListResult(beans.map { it.id }) }
}

/** [beans] in the order of [ids] (the core's answer); unknown ids drop out. */
fun beansInOrder(beans: List<Bean>, ids: List<String>): List<Bean> {
    val byId = beans.associateBy { it.id }
    return ids.mapNotNull { byId[it] }
}

/** The roaster directory's selections ([sort] is a core key; [region] null = every region). */
data class RoasterSelections(
    val sort: String,
    val descending: Boolean,
    val region: String?,
    val showDuplicates: Boolean,
)

/** One directory row: the roaster and its live / archived bag counts. */
data class RoasterRow(val roaster: Roaster, val bagCount: Int, val archivedCount: Int)

/**
 * The roaster directory: rows in order with their live and archived bag
 * counts, and the region options. A failing core call falls back to every
 * roaster in store order with no counts.
 */
fun roasterListView(
    roasters: List<Roaster>,
    beans: List<Bean>,
    selections: RoasterSelections,
    hits: SearchResults,
    core: (String) -> String = ::coreRoasterListView,
): RoasterListView = runCatching {
    val query = RoasterListQuery(
        sort = RoasterSort.entries.firstOrNull { it.string == selections.sort } ?: RoasterSort.BagCount,
        descending = selections.descending,
        region = selections.region,
        showDuplicates = selections.showDuplicates,
        hits = hits.scoredIds(),
    )
    val q = viewJson.encodeToString(RoasterListQuery.serializer(), query)
    viewJson.decodeFromString(
        RoasterListView.serializer(),
        core("""{"roasters":${libraryRoastersJson(roasters)},"beans":${libraryBeansJson(beans)},"query":$q}"""),
    )
}.getOrElse { RoasterListView(rows = roasters.map { RoasterListRow(it.id, 0u, 0u) }, regions = emptyList()) }

/** The view's rows resolved to their roasters; a stale id drops out. */
fun RoasterListView.resolve(roasters: List<Roaster>): List<RoasterRow> {
    val byId = roasters.associateBy { it.id }
    return rows.mapNotNull { r -> byId[r.id]?.let { RoasterRow(it, r.bagCount.toInt(), r.archivedCount.toInt()) } }
}

/** "N bags · M archived" — N is live bags only (#633), the archived ones a hint (#86). */
fun roasterBagCountLabel(row: RoasterRow): String {
    val base = "${row.bagCount} ${if (row.bagCount == 1) "bag" else "bags"}"
    return if (row.archivedCount > 0) "$base · ${row.archivedCount} archived" else base
}

/** A list's sort keys, labels, icons and default, from the core. */
fun sortKeys(list: ListKind, core: (String) -> String = ::coreListSortKeys): SortKeyList =
    viewJson.decodeFromString(
        SortKeyList.serializer(),
        core(viewJson.encodeToString(SortKeysInput.serializer(), SortKeysInput(list))),
    )

/** The bag sort's keys (asked of the core once). */
val beanSortKeys: SortKeyList by lazy { sortKeys(ListKind.Beans) }

/** The roaster sort's keys (asked of the core once). */
val roasterSortKeys: SortKeyList by lazy { sortKeys(ListKind.Roasters) }

/** The pills [coffee.crema.ui.components.CremaSortControl] draws. */
fun SortKeyList.controlKeys(): List<SortKey> = keys.map { SortKey(it.key, it.label, it.icon) }

/**
 * A saved sort, or the list's default when the saved key is no longer one of
 * its keys (a value saved before #622 / #633, such as Android's old `roast`).
 * The direction resets with it.
 */
fun SortKeyList.savedSort(key: String, descending: Boolean): Pair<String, Boolean> =
    if (keys.any { it.key == key }) key to descending else defaultKey to defaultDescending

/** The region after tapping [picked]: re-tapping the selected one clears it (every region). */
fun toggleRegion(current: String?, picked: String?): String? = if (picked == current) null else picked
