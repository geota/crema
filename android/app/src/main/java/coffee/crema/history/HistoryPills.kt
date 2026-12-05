package coffee.crema.history

import coffee.crema.core.FilterPills
import coffee.crema.core.FilterPillsInput
import coffee.crema.core.ListKind
import coffee.crema.core.SortKeyList
import kotlinx.serialization.json.Json
import coffee.crema.beans.sortKeys
import coffee.crema.core.filterPillsJson as coreFilterPills

private val pillJson = Json { ignoreUnknownKeys = true; encodeDefaults = true }

/** History's profile filter: the pills, then the rest for "More…", each with its count. */
data class ProfilePills(val pills: List<Pair<String, Int>>, val more: List<Pair<String, Int>>)

/**
 * The profile pills as the core splits them (X10, #643, `de1_domain::filter_pills`):
 * the six most used, plus the selected one when it is further down, and the
 * rest in a "More…" menu. Web asks the same function, so both shells cap the
 * row the same way. A failed core call shows every profile as a pill: no
 * profile becomes unpickable.
 */
fun profilePills(
    byProfile: List<Pair<String, Int>>,
    selected: String?,
    core: (String) -> String = ::coreFilterPills,
): ProfilePills {
    val counts = byProfile.toMap()
    return runCatching {
        val input = pillJson.encodeToString(FilterPillsInput.serializer(), FilterPillsInput(byProfile.map { it.first }, selected))
        val out = pillJson.decodeFromString(FilterPills.serializer(), core(input))
        ProfilePills(out.pills.map { it to (counts[it] ?: 0) }, out.more.map { it to (counts[it] ?: 0) })
    }.getOrElse {
        val all = byProfile + listOfNotNull(selected?.takeIf { it !in counts }?.let { it to 0 })
        ProfilePills(all, emptyList())
    }
}

/** History's sort keys, labels and icons from the core (#641): the same six on both shells. */
val historySortKeyList: SortKeyList by lazy { sortKeys(ListKind.Shots) }
