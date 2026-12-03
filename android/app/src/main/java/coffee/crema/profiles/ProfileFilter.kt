package coffee.crema.profiles

import coffee.crema.beans.sortKeys
import coffee.crema.core.ListKind
import coffee.crema.core.PickerItem
import coffee.crema.core.PickerRankInput
import coffee.crema.core.ProfileLibraryQuery
import coffee.crema.core.ProfileLibraryView
import coffee.crema.core.ProfileRow
import coffee.crema.core.ProfileSort
import coffee.crema.core.ProfileStatus
import coffee.crema.core.SortKeyList
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json
import coffee.crema.core.profileLibraryViewJson as coreProfileLibraryView
import coffee.crema.core.rankForPickerJson as coreRankForPicker

/*
 * The profile library and the Brew profile pickers, decided by the core
 * (#623, `de1_domain::profile_view`), the same rules web draws: the tablet
 * (ProfilesScreen) and phone (PhoneProfilesScreen) render [profileLibraryView]
 * and the pickers [rankProfilesForPicker]. Recent (newest first) is the
 * default sort ([profileSortKeys]). This file only maps the Kotlin profile
 * model to the core's rows and back.
 */

private val viewJson = Json { ignoreUnknownKeys = true; explicitNulls = false }

/** The profile library's sort keys, labels and default (asked of the core once). */
val profileSortKeys: SortKeyList by lazy { sortKeys(ListKind.Profiles) }

/** What the core reads of [this]; [lastUsedMs] is when it was last loaded, if ever. */
fun CremaProfile.toRow(lastUsedMs: Long?): ProfileRow = ProfileRow(
    id = id,
    name = name,
    notes = notes,
    tags = tags,
    author = author,
    roast = roast,
    beverageType = beverageType,
    doseG = dose,
    lastUsedMs = lastUsedMs,
    pinned = pinned,
)

/** The wire status for a stored status string; anything else reads as All. */
fun profileStatusOf(status: String): ProfileStatus = when (status) {
    "pinned" -> ProfileStatus.Pinned
    "hidden" -> ProfileStatus.Hidden
    else -> ProfileStatus.All
}

/** The wire sort for a stored sort key; anything else is the default (Recent). */
fun profileSortOf(key: String): ProfileSort = ProfileSort.entries.firstOrNull { it.string == key } ?: ProfileSort.Recent

/**
 * The library for the selections: [status] (all / pinned / hidden), [facet]
 * (a roast, `b:<beverage>` or `t:<tag>`, or null), [query], [sort] (a key of
 * [profileSortKeys]) and [sortDesc]. A failed core call shows the visible
 * profiles as they come, with no chips.
 */
fun profileLibraryView(
    profiles: List<CremaProfile>,
    hiddenProfileIds: Set<String>,
    lastUsed: Map<String, Long>,
    query: String,
    status: String,
    facet: String?,
    sort: String,
    sortDesc: Boolean,
    activeId: String?,
    core: (String) -> String = ::coreProfileLibraryView,
): ProfileLibraryView = runCatching {
    val rows = viewJson.encodeToString(ListSerializer(ProfileRow.serializer()), profiles.map { it.toRow(lastUsed[it.id]) })
    val hidden = viewJson.encodeToString(ListSerializer(String.serializer()), hiddenProfileIds.toList())
    val q = viewJson.encodeToString(
        ProfileLibraryQuery.serializer(),
        ProfileLibraryQuery(profileStatusOf(status), facet, query, profileSortOf(sort), sortDesc, activeId),
    )
    viewJson.decodeFromString(ProfileLibraryView.serializer(), core("""{"profiles":$rows,"hiddenIds":$hidden,"query":$q}"""))
}.getOrElse {
    ProfileLibraryView(
        ids = profiles.filter { it.id !in hiddenProfileIds }.map { it.id },
        status = ProfileStatus.All,
        statusChips = emptyList(),
        facetChips = emptyList(),
    )
}

/** The view's rows resolved to their profiles; a stale id drops out. */
fun ProfileLibraryView.resolve(profiles: List<CremaProfile>): List<CremaProfile> {
    val byId = profiles.associateBy { it.id }
    return ids.mapNotNull { byId[it] }
}

/** The status in effect as the screens key it (`all` / `pinned` / `hidden`). */
val ProfileLibraryView.statusKey: String get() = status.string

/**
 * A Brew picker's order (the core's `rank_for_picker`): the loaded profile,
 * then pinned, then the rest, each group in the order given (store order).
 * The phone Brew dropdown and the tablet switch popup share it, and so does
 * web. A failed core call keeps the order.
 */
fun rankProfilesForPicker(
    profiles: List<CremaProfile>,
    activeId: String?,
    core: (String) -> String = ::coreRankForPicker,
): List<CremaProfile> = runCatching {
    val input = PickerRankInput(profiles.map { PickerItem(it.id, it.pinned) }, activeId)
    val ids = viewJson.decodeFromString(
        ListSerializer(String.serializer()),
        core(viewJson.encodeToString(PickerRankInput.serializer(), input)),
    )
    val byId = profiles.associateBy { it.id }
    ids.mapNotNull { byId[it] }
}.getOrDefault(profiles)
