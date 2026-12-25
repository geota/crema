package coffee.crema.history

import java.util.Calendar

/*
 * Shot-history filter + sort — the search predicate, date-range filter, profile
 * filter, bean filter, and sort that the tablet (HistoryScreen) and phone
 * (PhoneHistoryScreen) share. Pure over the stored log so both shells list
 * shots identically (issue 28). The sort *fields* are `historySortKeys`
 * (ui.screens); this owns the predicate.
 */

/**
 * The shot log after search + date-range + profile filter + bean filter + sort.
 *
 * [range] is today / 7d / 30d / all; [sort] is date (default) / rating / profile /
 * bean / yield / time. [beanFilter] is a bag id (the bean detail's "See all N
 * shots" — scoped by the shot's frozen bean snapshot id), a
 * [COFFEE_FILTER_PREFIX] coffee key (every bag of one coffee, resolved through
 * [coffeeOf]), or null = no bean filter. [now] is the current epoch-ms (passed
 * in for testability); "today" counts shots since local midnight.
 */
fun <T : ShotMeta> filterAndSortShots(
    history: List<T>,
    query: String,
    range: String,
    profileFilter: String?,
    sort: String,
    sortDesc: Boolean,
    now: Long,
    beanFilter: String? = null,
    /**
     * Brew Log method scope (issue #10) — a normalized method string;
     * `"espresso"` covers machine shots + manual espresso logs. Null =
     * no method filter.
     */
    methodFilter: String? = null,
    /** A shot's coffee key ([shotCoffee] with the live library); snapshot-only by default. */
    coffeeOf: (ShotMeta) -> String? = { shotCoffee(it) { null }?.key },
    /** Only pinned shots (#311). */
    pinnedOnly: Boolean = false,
    /** The History chip (recipes-unified §4.6), as the index applies it ([inHistoryChip]). */
    chip: coffee.crema.core.HistoryChip = coffee.crema.core.HistoryChip.ALL,
    /**
     * Tags every listed shot carries (AND), through its effective tags
     * ([effectiveTags]): its own, else its live bag's ([liveTags]). #310
     * SPEC §6, owner question 2.
     */
    tagsAll: List<String> = emptyList(),
    /** A live bag's tags, by bag id; none by default. */
    liveTags: (beanId: String) -> List<String>? = { null },
    /**
     * The live libraries as the index takes them ([historyLiveOf]): the
     * search reads the bags' tags and the custom methods' labels. None by default.
     */
    live: coffee.crema.core.HistoryLive = coffee.crema.core.HistoryLive(beans = emptyList(), methods = emptyList()),
): List<T> {
    val dayMs = 24L * 60L * 60L * 1000L
    val startOfDay = Calendar.getInstance().apply {
        timeInMillis = now
        set(Calendar.HOUR_OF_DAY, 0); set(Calendar.MINUTE, 0)
        set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0)
    }.timeInMillis
    // The index's search rule, over these rows (#644): the same answer once it catches up.
    val searched = historySearch(history, query, live)
    val filtered = history.filter { s ->
        val matchesSearch = searched == null || s.id in searched
        val matchesRange = when (range) {
            "today" -> s.completedAtMs >= startOfDay
            "7d" -> s.completedAtMs >= now - 7L * dayMs
            "30d" -> s.completedAtMs >= now - 30L * dayMs
            else -> true
        }
        val matchesProfile = profileFilter == null || s.profileName == profileFilter
        val matchesBean = when {
            beanFilter == null -> true
            beanFilter.startsWith(COFFEE_FILTER_PREFIX) -> coffeeOf(s) == beanFilter.removePrefix(COFFEE_FILTER_PREFIX)
            else -> s.bean?.beanId == beanFilter
        }
        val matchesMethod = methodFilter == null || (s.methodOf ?: "espresso") == methodFilter
        val matchesTags = tagsAll.isEmpty() || effectiveTags(s, liveTags).let { tags -> tagsAll.all { it in tags } }
        matchesSearch && matchesRange && matchesProfile && matchesBean && matchesMethod && matchesTags && (!pinnedOnly || s.pinned) &&
            inHistoryChip(s, chip)
    }
    // SPEC §6's total order: the key, then the time, then the id, all the
    // sort's way, so ties come newest first under a descending sort and oldest
    // first under an ascending one, as the index orders them (#310 A2,
    // REVIEW-448 note 6).
    val byKey: Comparator<T> = when (sort) {
        "rating" -> compareBy { it.rating ?: 0 }
        "profile" -> compareBy { it.profileName?.lowercase() ?: "" }
        "bean" -> compareBy { it.beanLabel?.lowercase() ?: "" }
        "yield" -> compareBy { it.yieldG ?: 0f }
        "time" -> compareBy { it.durationMs }
        else -> compareBy { 0 }
    }
    val asc = byKey.thenBy { it.completedAtMs }.thenBy { it.id }
    return filtered.sortedWith(if (sortDesc) asc.reversed() else asc)
}

/**
 * A shot's effective tags (#310 SPEC §6): its own when it has any, else its
 * live bag's ([liveTags], by bag id). Matched exactly, as the core does.
 */
fun effectiveTags(s: ShotMeta, liveTags: (beanId: String) -> List<String>?): List<String> =
    s.tags.ifEmpty { s.bean?.beanId?.let(liveTags).orEmpty() }

/**
 * [nowMs] floored to the minute — the `now` the History screens pass to
 * [filterAndSortShots], so the memoized result stays valid across the many
 * recompositions a minute can bring instead of re-filtering and re-sorting the
 * whole log on each. Range edges move by under a minute, which no range can
 * show.
 */
fun minuteBucket(nowMs: Long): Long = nowMs - Math.floorMod(nowMs, 60_000L)

/** Milliseconds from [nowMs] to the next [minuteBucket]; never 0, so a loop that
 *  waits this long always moves on. */
fun msToNextMinute(nowMs: Long): Long = 60_000L - Math.floorMod(nowMs, 60_000L)

private val searchJson = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }

/** What the core's search reads of [s], in Android's `row_json` keys. */
private fun searchRow(s: ShotMeta): kotlinx.serialization.json.JsonObject = kotlinx.serialization.json.buildJsonObject {
    fun str(key: String, v: String?) { if (v != null) put(key, kotlinx.serialization.json.JsonPrimitive(v)) }
    str("id", s.id)
    put("completedAtMs", kotlinx.serialization.json.JsonPrimitive(s.completedAtMs))
    str("profileName", s.profileName)
    str("brewMethod", s.brewMethod)
    str("brewMethodLabel", s.brewMethodLabel)
    str("recipeName", s.recipeName)
    str("notes", s.notes)
    str("nextPlan", s.nextPlan)
    str("barista", s.barista)
    str("drinker", s.drinker)
    str("grinderModel", s.grinderModel)
    put("tags", kotlinx.serialization.json.JsonArray(s.tags.map { kotlinx.serialization.json.JsonPrimitive(it) }))
    s.bean?.let { b ->
        // Its own builder's put: the outer `str` writes the row, not the bag.
        put("bean", kotlinx.serialization.json.buildJsonObject {
            for ((k, v) in listOf("beanId" to b.beanId, "name" to b.name, "roasterName" to b.roasterName, "grinder" to b.grinder)) {
                if (v != null) put(k, kotlinx.serialization.json.JsonPrimitive(v))
            }
        })
    }
}

/** [live] (a UniFFI record) as the core's `Live` JSON. */
private fun liveJson(live: coffee.crema.core.HistoryLive): kotlinx.serialization.json.JsonObject =
    kotlinx.serialization.json.buildJsonObject {
        put("beans", kotlinx.serialization.json.JsonArray(live.beans.map { b ->
            kotlinx.serialization.json.buildJsonObject {
                put("beanId", kotlinx.serialization.json.JsonPrimitive(b.beanId))
                put("name", kotlinx.serialization.json.JsonPrimitive(b.name))
                b.roaster?.let { put("roaster", kotlinx.serialization.json.JsonPrimitive(it)) }
                put("tags", kotlinx.serialization.json.JsonArray(b.tags.map { kotlinx.serialization.json.JsonPrimitive(it) }))
            }
        }))
        put("methods", kotlinx.serialization.json.JsonArray(live.methods.map { m ->
            kotlinx.serialization.json.buildJsonObject {
                put("method", kotlinx.serialization.json.JsonPrimitive(m.method))
                put("label", kotlinx.serialization.json.JsonPrimitive(m.label))
            }
        }))
    }

/**
 * The ids of [rows] the typed [text] matches, by the index's rule (the core's
 * `history_search`, #644): folded (case and accents), none under 3
 * characters, one field at a time (profile, method, recipe, notes, next-time
 * plan, the bag's name, roaster and grinder, the grinder model, barista,
 * drinker), the row's live custom-method label, and its effective tags (its
 * own, else its live bag's). Null is no search: every row is in. A failed core
 * call is no search too, so a search can't hide a shot by failing.
 */
fun historySearch(rows: List<ShotMeta>, text: String, live: coffee.crema.core.HistoryLive): Set<String>? = runCatching {
    if (text.isBlank()) return@runCatching null
    val input = kotlinx.serialization.json.buildJsonObject {
        put("rows", kotlinx.serialization.json.JsonArray(rows.map(::searchRow)))
        put("text", kotlinx.serialization.json.JsonPrimitive(text))
        put("live", liveJson(live))
    }
    val out = searchJson.parseToJsonElement(coffee.crema.core.historySearchJson(input.toString())).let { it as kotlinx.serialization.json.JsonObject }
    val searched = (out["searched"] as? kotlinx.serialization.json.JsonPrimitive)?.content == "true"
    if (!searched) null else (out["ids"] as kotlinx.serialization.json.JsonArray).map { (it as kotlinx.serialization.json.JsonPrimitive).content }.toSet()
}.getOrNull()

/** Prefix that marks a bean-filter value as a coffee key, not a bag id. */
const val COFFEE_FILTER_PREFIX = "coffee:"

/**
 * The grouping key for "the same coffee": roaster + coffee name, trimmed,
 * case-folded and whitespace-collapsed (the roaster duplicate merge's name
 * rule). Null without a coffee name. Mirrors the web `coffeeKey`.
 */
fun coffeeKey(name: String?, roaster: String?): String? {
    fun norm(v: String?) = v.orEmpty().trim().lowercase().replace(Regex("\\s+"), " ")
    val n = norm(name)
    if (n.isEmpty()) return null
    return "${norm(roaster)}|$n"
}

/** The coffee a shot was pulled with. */
data class ShotCoffee(val key: String, val name: String, val roaster: String?)

/**
 * Resolve the coffee a shot was pulled with: a bag still in the library answers
 * via [live] (name + roaster, so a rename keeps every bag's shots together and
 * a merged duplicate roaster resolves to its canonical row); otherwise the
 * frozen snapshot answers. Mirrors the web `shotCoffee`.
 */
fun shotCoffee(s: ShotMeta, live: (beanId: String) -> Pair<String, String?>?): ShotCoffee? {
    val bean = s.bean ?: return null
    val fromLive = bean.beanId?.let(live)
    val name = (fromLive?.first ?: bean.name).trim()
    val roaster = (if (fromLive != null) fromLive.second else bean.roasterName)?.trim()?.takeIf { it.isNotEmpty() }
    val key = coffeeKey(name, roaster) ?: return null
    return ShotCoffee(key, name, roaster)
}

/** One bean-filter choice: the filter value and its label. */
data class BeanFilterOption(val key: String, val label: String)

/**
 * The bean filter's choices after "All": when [current] is a single bag (the
 * bean detail's deep link), a "This bag · name" entry first, then every coffee
 * with shots, most shots first. A coffee name two roasters share gets the
 * roaster appended. Picking a coffee lists every bag of it.
 */
fun beanFilterOptions(
    history: List<ShotMeta>,
    live: (beanId: String) -> Pair<String, String?>?,
    current: String?,
): List<BeanFilterOption> {
    val coffees = history.mapNotNull { shotCoffee(it, live) }
    val counts = coffees.groupingBy { it.key }.eachCount()
    val firstByKey = coffees.distinctBy { it.key }
    val nameCounts = firstByKey.groupingBy { it.name.lowercase() }.eachCount()
    val options = firstByKey
        .sortedWith(compareByDescending<ShotCoffee> { counts[it.key] ?: 0 }.thenBy { it.name.lowercase() })
        .map { c ->
            val label = if ((nameCounts[c.name.lowercase()] ?: 0) > 1 && c.roaster != null) "${c.name} · ${c.roaster}" else c.name
            BeanFilterOption(COFFEE_FILTER_PREFIX + c.key, label)
        }
    val bag = current?.takeIf { !it.startsWith(COFFEE_FILTER_PREFIX) } ?: return options
    val bagName = live(bag)?.first?.trim()?.takeIf { it.isNotEmpty() }
        ?: history.firstOrNull { it.bean?.beanId == bag }?.bean?.name?.trim()?.takeIf { it.isNotEmpty() }
        ?: "Unnamed bag"
    return listOf(BeanFilterOption(bag, "This bag · $bagName")) + options
}

/**
 * Names already used for [field] (`"barista"` / `"drinker"`), most recent
 * first, de-duplicated case-insensitively (newest spelling wins). Feeds the
 * shot editor's suggestions. Mirrors the web `recentNames`.
 */
fun recentNames(history: List<ShotMeta>, field: String): List<String> {
    val seen = HashSet<String>()
    return history.sortedByDescending { it.completedAtMs }.mapNotNull { s ->
        val name = (if (field == "barista") s.barista else s.drinker)?.trim()?.takeIf { it.isNotEmpty() }
        name?.takeIf { seen.add(it.lowercase()) }
    }
}

/**
 * The live library lookup [shotCoffee] wants: a bag's name and roaster name,
 * with a merged duplicate roaster (`canonicalRoasterId`) resolved to the row it
 * was merged into. Null for a bag no longer in the library.
 */
fun liveCoffeeLookup(
    beans: List<coffee.crema.core.Bean>,
    roasters: List<coffee.crema.core.Roaster>,
): (String) -> Pair<String, String?>? {
    val beansById = beans.associateBy { it.id }
    val roastersById = roasters.associateBy { it.id }
    return { id ->
        beansById[id]?.let { bean ->
            val roaster = bean.roasterId?.let { roastersById[it] }
            val canonical = roaster?.canonicalRoasterId?.let { roastersById[it] } ?: roaster
            bean.name to canonical?.name
        }
    }
}

/**
 * Whether [s] is under [chip], as the index decides it (core `de1-history`'s
 * derive and `sql.rs`): Shots are DE1 shot rows (no brew method, not a
 * run-only row), in a run or not; Recipes are rows with a run id or a
 * legacy recipe name, old guided brews included.
 */
fun inHistoryChip(s: ShotMeta, chip: coffee.crema.core.HistoryChip): Boolean = when (chip) {
    coffee.crema.core.HistoryChip.ALL -> true
    coffee.crema.core.HistoryChip.SHOTS -> s.brewMethod == null && !s.runOnly
    coffee.crema.core.HistoryChip.RECIPES -> {
        val runId = ((s.run as? kotlinx.serialization.json.JsonObject)?.get("runId") as? kotlinx.serialization.json.JsonPrimitive)
            ?.takeIf { it.isString }?.content
        !runId.isNullOrBlank() || !s.recipeName.isNullOrBlank()
    }
}
