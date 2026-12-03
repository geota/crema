package coffee.crema.beans

import coffee.crema.core.BeanFilterQuery
import coffee.crema.core.BeanFilterResult
import coffee.crema.core.BeanStatusFilter

/*
 * The bag list's filter rail — what the tablet (BeansScreen) and phone
 * (PhoneBeansScreen) share.
 *
 * The FACETS — status (archived is one more status, geota/crema#124), "include
 * archived", roast band, tags, the roaster scope — and every chip's count run
 * in the core with the sort and the pinning ([beanListView], over
 * `de1_domain::bean_list_view`, #622), the same function the web PWA calls, so
 * the lists and their badges agree. Before #124 this file held one
 * single-select facet: picking Archived dropped the roast chip and every roast
 * chip silently hid archived bags, so the archive could be sorted but never
 * filtered.
 */

/**
 * The filter rail's selections — independent axes that compose.
 *
 * [status] is all / active / frozen / favourite / archived; [roast] is light /
 * medium / dark or null; [tags] must all be on the bag; [includeArchived] mixes
 * archived bags (dimmed) into All / Favourite; [roasterId] is the #86 shelf.
 */
data class BeanFacets(
    val status: String = "all",
    val includeArchived: Boolean = false,
    val roast: String? = null,
    val tags: Set<String> = emptySet(),
    val roasterId: String? = null,
)

/** [BeanFacets] as the core's [BeanFilterQuery] (the search goes in as hits). */
fun BeanFacets.toCoreFilter(): BeanFilterQuery = BeanFilterQuery(
    status = BeanStatusFilter.entries.firstOrNull { it.string == status } ?: BeanStatusFilter.All,
    includeArchived = includeArchived,
    roast = roast,
    tags = tags.toList(),
    roasterId = roasterId,
)

/**
 * Chip counts keyed by chip id (all / active / favourite / frozen / archived /
 * light / medium / dark), from the same core result as the list — so a badge
 * always equals what tapping its chip shows, given the other selections.
 */
fun BeanFilterResult.chipCounts(): Map<String, Int> = mapOf(
    "all" to statusCounts.all.toInt(),
    "active" to statusCounts.active.toInt(),
    "favourite" to statusCounts.favourite.toInt(),
    "frozen" to statusCounts.frozen.toInt(),
    "archived" to statusCounts.archived.toInt(),
    "light" to roastCounts.light.toInt(),
    "medium" to roastCounts.medium.toInt(),
    "dark" to roastCounts.dark.toInt(),
)

/**
 * Whether the "Include archived" chip changes anything for [facets]: only
 * under All / Favourite (Archived is already archived-only, Active / Frozen
 * never include them) and outside a roaster shelf (which always does).
 */
fun includeArchivedApplies(facets: BeanFacets): Boolean =
    facets.roasterId == null && (facets.status == "all" || facets.status == "favourite")
