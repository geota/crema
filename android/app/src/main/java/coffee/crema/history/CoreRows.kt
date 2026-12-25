package coffee.crema.history

import coffee.crema.visualizer.wireSample
import coffee.crema.visualizer.wireShotJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject

/*
 * #1262, X67: the one writer of stage 2's rows. Every row is in the core's
 * shape (the shape the core writes and a backup carries): the shot whole, its
 * curve, profile and brew series in the row. A row stored already is
 * patched, field by field: only what the write changes is touched, so a
 * field this app doesn't model (one a newer core or the recipe capture wrote)
 * stays as it was. Each row is checked by decoding it before it's written.
 */

/**
 * The row to write for [target], whole, over [base] (the row stored now, or a
 * backup's own row), or new when there is none. Over a base, only the fields
 * whose encoding moves from the base's shot to [target] change.
 */
internal fun coreRowJson(tables: HistoryTables, base: JsonObject?, target: StoredShot): String {
    val next = wireShotJson(target, forBackup = true)
    if (base == null || !isNativeRow(base)) return next.toString()
    val was = runCatching { tables.decodeRow(base.toString()).shot }.getOrNull() ?: return next.toString()
    return patched(base, wireShotJson(was, forBackup = true), next).toString()
}

/**
 * [base] with each change from [from] to [to]: a key [to] adds or changes is
 * set, a key it drops is removed, an object in both is patched the same way.
 * A key neither encodes ([base]'s own) stays.
 */
internal fun patched(base: JsonObject, from: JsonObject, to: JsonObject): JsonObject {
    val out = LinkedHashMap<String, JsonElement>(base)
    for (key in from.keys + to.keys) {
        val a = from[key]
        val b = to[key]
        if (a == b) continue
        if (b == null) {
            out.remove(key)
            continue
        }
        val here = base[key]
        out[key] = if (a is JsonObject && b is JsonObject && here is JsonObject) patched(here, a, b) else b
    }
    return JsonObject(out)
}

/**
 * Why [raw] doesn't hold [target], or null when it does: its curve, profile,
 * brew series and every other field ([HistoryRowUpgrade.diff]'s rules).
 * [ignoreRun]: the run link and recipe name, which the core relinks or
 * clears as it takes the row, aside. [ignoreDebit]: `bagDebit` too, once the
 * store alone writes it (X70).
 */
internal fun coreRowMismatch(
    tables: HistoryTables,
    raw: String,
    target: StoredShot,
    ignoreRun: Boolean = false,
    ignoreDebit: Boolean = false,
): String? {
    val back = runCatching { tables.decodeRow(raw).shot }.getOrElse { return "doesn't read back: ${it.message}" }
    // As the core's shape holds a sample ([wireSample]): a frame not known is 0, a channel at 0 is none.
    if (back.samples != target.samples.map(::wireSample)) return "its curve (${back.samples.size} samples, ${target.samples.size} written)"
    if (back.profile != target.profile) return "its profile"
    if (back.brewSeries != target.brewSeries) return "its brew series"
    fun bare(s: StoredShot) = s.copy(samples = emptyList(), profile = null, brewSeries = null)
        .let { if (ignoreRun) it.copy(run = null, recipeName = null) else it }
        .let { if (ignoreDebit) it.copy(bagDebitG = null) else it }
    return HistoryRowUpgrade.diff(bare(back), bare(target))
}

/** [raw] asking the store to take from its bag as it lands (X70): the field is read there and never stored. */
internal fun asking(raw: String, debit: DebitNow): String =
    JsonObject(parseRow(raw) + ("debitNow" to Json.encodeToJsonElement(DebitNow.serializer(), debit))).toString()

internal fun parseRow(raw: String): JsonObject = Json.parseToJsonElement(raw).jsonObject

/** A row ready to write in the core's shape: [raw] holds [target]; [profileLeft]: the shot's profile, which the core can't read, was left out. */
internal class CoreRow(val raw: String, val target: StoredShot, val profileLeft: Boolean)

/**
 * The row for [target] over [base] ([coreRowJson]), checked by decoding it.
 * A profile the core can't read is left out, as a backup's restore leaves
 * it. Throws when the row can't hold [target].
 */
internal fun coreRow(tables: HistoryTables, base: JsonObject?, target: StoredShot): CoreRow {
    val raw = coreRowJson(tables, base, target)
    val why = coreRowMismatch(tables, raw, target) ?: return CoreRow(raw, target, false)
    if (target.profile != null) {
        val bare = target.copy(profile = null)
        val bareRaw = coreRowJson(tables, base, bare)
        if (coreRowMismatch(tables, bareRaw, bare) == null) return CoreRow(bareRaw, bare, true)
    }
    throw CoreRowRefused("Shot ${target.id} can't be written in the core's shape: $why")
}

/**
 * A write the core writer refuses for what it holds, not for a failure of
 * the moment: written again, it is refused again. So it isn't journaled to
 * be tried at the next launch, and a journal line refused at a launch is
 * kept aside rather than holding the rest back.
 */
internal class CoreRowRefused(message: String) : IllegalStateException(message)

/**
 * [shot] with the parts it lacks from [before], the shot stored now: empty
 * samples, a null profile or brew series keep the stored one (M10, the
 * backfill rule); [fillProfile] when neither has a profile.
 */
internal fun keepingStored(shot: StoredShot, before: StoredShot?, fillProfile: JsonObject? = null): StoredShot = shot.copy(
    samples = shot.samples.ifEmpty { before?.samples.orEmpty() },
    profile = shot.profile ?: before?.profile ?: fillProfile,
    brewSeries = shot.brewSeries ?: before?.brewSeries,
)

/**
 * The shot [stored] holds whole: in the core's shape its own row; a flat row
 * (a file not yet upgraded) with its `shot_heavy` parts [heavy] and its curve
 * from [series]. A curve that can't be read now throws.
 */
internal fun storedWhole(tables: HistoryTables, series: SeriesFiles, id: String, stored: JsonObject, heavy: coffee.crema.core.HistoryHeavyRow?): StoredShot {
    val shot = tables.decodeRow(stored.toString()).shot
    if (isNativeRow(stored)) return shot
    val samples = when (val s = series.peek(id)) {
        is SeriesRead.Found -> s.samples
        SeriesRead.Absent, SeriesRead.Corrupt -> emptyList()
        is SeriesRead.Unavailable -> error("the curve of $id can't be read now: ${s.error}")
    }
    return shot.copy(samples = samples, profile = tables.decodeProfile(heavy?.profileJson), brewSeries = tables.decodeBrewSeries(heavy?.brewSeriesJson))
}

/**
 * What [after] changes in [before], a recipe shot's, beyond its annotations
 * and sync ids (#1034), or null when nothing else: its recorded facts stay as
 * the capture wrote them. The run link and recipe name aside: the core keeps
 * those itself. A curve [before] lacks is no change: a restore or a pull may
 * fill it, and with it a length of 0, never put another over one there.
 */
internal fun recipeFactChange(before: StoredShot, after: StoredShot): String? {
    val fills = before.samples.isEmpty() && after.samples.isNotEmpty()
    val kept = after.copy(
        samples = if (fills) before.samples else after.samples,
        durationMs = if (fills && before.durationMs == 0L) before.durationMs else after.durationMs,
        rating = before.rating, notes = before.notes, nextPlan = before.nextPlan,
        barista = before.barista, drinker = before.drinker, pinned = before.pinned,
        privacy = before.privacy, tags = before.tags, grindSetting = before.grindSetting,
        grindRpm = before.grindRpm, visualizerId = before.visualizerId, decentId = before.decentId,
        visualizerUpdatedAt = before.visualizerUpdatedAt, run = before.run, recipeName = before.recipeName,
    )
    if (kept.samples.map(::wireSample) != before.samples.map(::wireSample)) return "its curve"
    if (kept.profile != before.profile) return "its profile"
    if (kept.brewSeries != before.brewSeries) return "its brew series"
    return HistoryRowUpgrade.diff(kept, before)
}

/** Whether [run], a row's run link, is to a recipe run captured here, so its recorded facts stay: the core's `is_own_run`. A mirror's copy of a hub's run isn't. */
internal fun isRecipeRun(run: JsonElement?): Boolean =
    run is JsonObject && coffee.crema.core.recipeCall("is_own_run", JsonObject(mapOf("run" to run)).toString()) == "true"
