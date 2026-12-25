package coffee.crema.history

import coffee.crema.core.ShotBean
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json

/*
 * Shot detail's one save model (X43, amended 2026-12-10): every field edit on
 * a shot's detail (rating, notes, next plan, tags, grind and speed, bean,
 * grinder, barista and drinker, privacy, a machine shot's dose, the TDS,
 * a logged brew's facts) waits in one [ShotEditDraft] until Save, which writes the row
 * once, re-settles the bags once and syncs once
 * (`LibraryController.saveShotEdits`); Discard drops it. Web's
 * `#lib/history/shot-edits.ts` is the same model.
 *
 * Each field holds what the edit made of it, worked out when it was edited
 * with the same rules the single saves use (the core's grind and speed
 * rules, the bean snapshot, the core's dose edit), so [applyTo] only lays the
 * values on. It lays them on the row as it stands, so a change from
 * elsewhere to a field this draft doesn't touch stays, and tags go on as a
 * net change (#626, #942): a tag the website added meanwhile is kept.
 */

/** A field set by the draft; `null` for the field itself means untouched. */
data class Edit<out T>(val value: T)

/** The grind and speed a grind or speed edit left (the core's `grind_edit_rpm` / `rpm_edit_grind`). */
data class GrindEdit(val grindSetting: String?, val grindRpm: Int?, val clearBeanGrind: Boolean = false)

/** The grinder a shot names and the owned grinder that name finds (core `grinder_named`). */
data class GrinderEdit(val name: String?, val grinderId: String?)

/** One shot detail's pending edits; every field null = untouched. */
data class ShotEditDraft(
    val shotId: String,
    /** 0 clears. */
    val rating: Int? = null,
    /** As typed; blank clears on Save. */
    val notes: String? = null,
    /** As typed; blank clears on Save. */
    val nextPlan: String? = null,
    /** The tags as the field shows them, and the tags they were edited from. */
    val tags: List<String>? = null,
    val tagsBase: List<String> = emptyList(),
    val grind: GrindEdit? = null,
    val grinder: Edit<GrinderEdit>? = null,
    /** The new bag's snapshot (null = no bag). Save takes a fresh one from the library. */
    val bean: Edit<ShotBean?>? = null,
    val barista: Edit<String?>? = null,
    val drinker: Edit<String?>? = null,
    val privacy: Edit<String?>? = null,
    /** A machine shot's dose as the core's edit leaves it; a logged brew's dose (source kept). */
    val dose: EditedDose? = null,
    /** The TDS field as typed, percent; blank clears it (#767). */
    val tds: String? = null,
    val waterG: Float? = null,
    val yieldG: Float? = null,
    val brewTempC: Float? = null,
    val durationMs: Long? = null,
    val completedAtMs: Long? = null,
    /**
     * A tag typed in the tags field and not yet added (no Done, the field
     * still focused): Save adds it, and it counts as unsaved, so neither the
     * leave guard nor a Save before the field commits loses it (PR #1014
     * review 8). [ShotEditSession.shown] leaves it out, so the chips don't
     * grow while it's typed.
     */
    val tagsTyped: String? = null,
    /** The date field holds a refused date: Save is off until it's corrected (review 11). */
    val dateRefused: Boolean = false,
    /**
     * The row as stored when the draft began. A field edited back to its
     * value is dropped ([pruned]), and Save refuses a field whose stored
     * value moved since ([conflicts]) rather than writing over it (review 6).
     */
    val base: ShotRow? = null,
) {
    /**
     * [row] with this draft's edits on it; [freshBean] overrides the snapshot
     * taken at edit time. [typed] lays on the tag still being typed
     * ([tagsTyped]), as Save does.
     */
    fun applyTo(row: ShotRow, freshBean: Edit<ShotBean?>? = null, typed: Boolean = true): ShotRow {
        var next = row
        val beanEdit = freshBean ?: bean
        // The same attribution changes nothing (setShotBean's rule).
        if (beanEdit != null && beanEdit.value?.beanId != row.bean?.beanId) next = next.copy(bean = beanEdit.value)
        grinder?.value?.let { next = next.copy(grinderModel = it.name, grinderId = it.grinderId) }
        grind?.let { g ->
            next = next.copy(
                grindSetting = g.grindSetting,
                grindRpm = g.grindRpm,
                bean = if (g.clearBeanGrind) next.bean?.copy(grinderSetting = null) else next.bean,
            )
        }
        val manual = row.isManualLog
        dose?.let { d ->
            // An unchanged dose is no edit, though the core's would call it typed.
            if (d.doseG != row.doseG) {
                next = if (manual) next.copy(doseG = d.doseG) else next.copy(doseG = d.doseG, doseSource = d.doseSource)
            }
        }
        if (manual) {
            waterG?.let { next = next.copy(waterG = it) }
            yieldG?.let { next = next.copy(yieldG = it) }
            brewTempC?.let { next = next.copy(brewTempC = it) }
            durationMs?.let { next = next.copy(durationMs = it) }
            completedAtMs?.let { next = next.copy(completedAtMs = it) }
        }
        // The extraction follows the TDS, the dose and the yield. A row with
        // neither value and no TDS typed has nothing to work out.
        val measured = row.tds != null || row.extractionYield != null
        if (tds != null || (measured && (next.doseG != row.doseG || next.yieldG != row.yieldG))) {
            val reading = shotExtraction(row, next, tds)
            if (reading.changed) next = next.copy(tds = reading.tds?.toFloat(), extractionYield = reading.extractionYield?.toFloat())
        }
        rating?.let { r -> next = next.copy(rating = r.coerceIn(0, 5).takeIf { it > 0 }) }
        notes?.let { next = next.copy(notes = it.ifBlank { null }) }
        nextPlan?.let { next = next.copy(nextPlan = it.ifBlank { null }) }
        barista?.let { next = next.copy(barista = it.value?.trim()?.ifEmpty { null }) }
        drinker?.let { next = next.copy(drinker = it.value?.trim()?.ifEmpty { null }) }
        privacy?.let { next = next.copy(privacy = it.value) }
        tags?.let { shown ->
            val added = shown.filter { t -> tagsBase.none { it == t } }
            val removed = tagsBase.filter { t -> shown.none { it == t } }
            // Added and taken away again is no edit at all.
            if (added.isNotEmpty() || removed.isNotEmpty()) {
                next = next.copy(tags = normalizedTags(row.tags.filter { it !in removed } + added))
            }
        }
        if (typed) {
            val more = typedTags(tagsTyped).filter { t -> next.tags.none { it.equals(t, ignoreCase = true) } }
            if (more.isNotEmpty()) next = next.copy(tags = normalizedTags(next.tags + more))
        }
        return next
    }

    /** Whether Save would change [row]: the net change, so a dose stepped up and back is none. */
    fun changes(row: ShotRow): Boolean = row.id == shotId && applyTo(row) != row

    /**
     * The tags field now shows [wanted], edited from [shown] (the tags as the
     * detail showed them, the draft applied). The draft keeps every tag the
     * user added and took away across edits, so a tag that arrived from the
     * website meanwhile, then taken away here, goes too (review 10), and one
     * the user never touched stays.
     */
    fun withTags(shown: List<String>, wanted: List<String>): ShotEditDraft {
        val oldBase = if (tags == null) emptyList() else tagsBase
        val oldWanted = tags ?: emptyList()
        val added0 = oldWanted.filter { it !in oldBase }
        val removed0 = oldBase.filter { it !in oldWanted }
        val addedNow = wanted.filter { it !in shown }
        val removedNow = shown.filter { it !in wanted }
        val added = (added0 + addedNow).distinct().filter { it !in removedNow }
        val removed = (removed0 + removedNow).distinct().filter { it !in addedNow }
        return copy(tags = wanted, tagsBase = (removed + wanted.filter { it !in added }).distinct())
    }

    /** The TDS field holds a value the core refuses: Save is off until it's corrected. */
    val tdsRefused: Boolean by lazy(LazyThreadSafetyMode.PUBLICATION) {
        tds != null && tdsRefused(tds)
    }

    /** Whether the draft has anything the user hasn't saved: a net change, or a refused date or TDS waiting. */
    fun unsaved(row: ShotRow): Boolean = row.id == shotId && (dateRefused || tdsRefused || applyTo(row) != row)

    /** Whether Save may run on [row]: a net change and no refused date or TDS. */
    fun saveable(row: ShotRow): Boolean = !dateRefused && !tdsRefused && changes(row)

    /**
     * This draft without the fields that leave [base] as it was: a field
     * stepped away and back is no edit, so it never writes over a newer
     * value from elsewhere (review 6). Unchanged without a [base].
     */
    fun pruned(): ShotEditDraft {
        val b = base ?: return this
        val none = ShotEditDraft(shotId, base = b)
        fun ShotEditDraft.moves() = applyTo(b) != b
        val keepTags = tags != null && none.copy(tags = tags, tagsBase = tagsBase).moves()
        return copy(
            rating = rating?.takeIf { none.copy(rating = it).moves() },
            // The text fields show the draft's text as typed: they go only when
            // the text is the stored text exactly, so a space typed into a blank
            // field isn't taken back from under the cursor.
            notes = notes?.takeIf { it != b.notes.orEmpty() },
            nextPlan = nextPlan?.takeIf { it != b.nextPlan.orEmpty() },
            tags = tags.takeIf { keepTags },
            tagsBase = if (keepTags) tagsBase else emptyList(),
            grind = grind?.takeIf { none.copy(grind = it).moves() },
            grinder = grinder?.takeIf { none.copy(grinder = it).moves() },
            bean = bean?.takeIf { none.copy(bean = it).moves() },
            barista = barista?.takeIf { none.copy(barista = it).moves() },
            drinker = drinker?.takeIf { none.copy(drinker = it).moves() },
            privacy = privacy?.takeIf { none.copy(privacy = it).moves() },
            dose = dose?.takeIf { none.copy(dose = it).moves() },
            tds = tds?.takeIf { it != shotExtraction(b, b, null).tdsField },
            waterG = waterG?.takeIf { none.copy(waterG = it).moves() },
            yieldG = yieldG?.takeIf { none.copy(yieldG = it).moves() },
            brewTempC = brewTempC?.takeIf { none.copy(brewTempC = it).moves() },
            durationMs = durationMs?.takeIf { none.copy(durationMs = it).moves() },
            completedAtMs = completedAtMs?.takeIf { none.copy(completedAtMs = it).moves() },
            tagsTyped = tagsTyped?.takeIf { it.isNotBlank() },
        )
    }

    /**
     * The fields this draft changes whose stored value in [stored] moved
     * since the draft began ([base]): another device, a Visualizer pull. Save
     * refuses rather than write over them (review 6). Tags never conflict:
     * they go on as a net change. Empty without a [base].
     */
    fun conflicts(stored: ShotRow): List<String> {
        val b = base ?: return emptyList()
        val out = ArrayList<String>()
        fun check(name: String, touched: Boolean, read: (ShotRow) -> Any?) {
            if (touched && read(b) != read(stored)) out += name
        }
        check("rating", rating != null) { it.rating }
        check("notes", notes != null) { it.notes }
        check("next time", nextPlan != null) { it.nextPlan }
        check("grind", grind != null) { it.grindSetting to it.grindRpm }
        check("grinder", grinder != null) { it.grinderModel to it.grinderId }
        check("bean", bean != null) { it.bean?.beanId }
        check("barista", barista != null) { it.barista }
        check("drinker", drinker != null) { it.drinker }
        check("privacy", privacy != null) { it.privacy }
        check("dose", dose != null) { it.doseG }
        check("TDS", tds != null) { it.tds }
        check("water", waterG != null) { it.waterG }
        check("yield", yieldG != null) { it.yieldG }
        check("temperature", brewTempC != null) { it.brewTempC }
        check("time", durationMs != null) { it.durationMs }
        check("date", completedAtMs != null) { it.completedAtMs }
        return out
    }
}

/**
 * What a Save refused over a newer stored value says (review 6): which
 * fields, and that a second Save writes the user's values over them. Web's
 * `shotConflictMessage` is the same text.
 */
fun shotConflictMessage(fields: List<String>): String {
    val names = when (fields.size) {
        0 -> "this shot"
        1 -> "the ${fields[0]}"
        else -> "the " + fields.dropLast(1).joinToString(", ") + " and " + fields.last()
    }
    return "Not saved: $names changed elsewhere since you started editing. " +
        "Save again to replace it with your edit, or Discard changes to keep it."
}

/** The tags [typed] text names: comma-separated, trimmed, each once. */
fun typedTags(typed: String?): List<String> =
    typed.orEmpty().split(',').map { it.trim() }.filter { it.isNotEmpty() }.distinctBy { it.lowercase() }

/** What a shot detail Save did. */
sealed interface ShotSaveResult {
    /** Written: the draft goes. */
    data object Saved : ShotSaveResult

    /** Nothing to write: no net change, or the row is gone. The draft goes. */
    data object Unchanged : ShotSaveResult

    /** Refused (a refused date or TDS, a refused bag move): nothing written, the draft stays. */
    data object Refused : ShotSaveResult

    /**
     * Refused because [fields] changed elsewhere since the draft began
     * ([ShotEditDraft.conflicts]); [row] is the row as stored now. Nothing
     * written; the draft stays, re-based on [row], so a second Save writes
     * the user's values on purpose.
     */
    data class Conflict(val fields: List<String>, val row: ShotRow) : ShotSaveResult
}

/** What a Save does besides the row write, from the row before and after. */
data class ShotEditEffects(
    /** Mark the uploaded copy's annotations (rating, notes, privacy, grind, grinder, bean, dose). */
    val annotations: Boolean,
    /** Mark the uploaded copy's barista. */
    val barista: Boolean,
    /** The TDS or the extraction changed: mark the uploaded copy's. */
    val extraction: Boolean,
    /** The tags changed: mark the net change. */
    val tags: Boolean,
    /** The bag or the dose changed: the bags re-settle. */
    val bean: Boolean,
    val dose: Boolean,
) {
    /** One PATCH to the uploaded copy. */
    val patch: Boolean get() = annotations || barista || extraction || tags

    companion object {
        fun between(before: ShotRow, after: ShotRow): ShotEditEffects {
            val dose = before.doseG != after.doseG
            val bean = before.bean?.beanId != after.bean?.beanId
            val annotations = before.rating != after.rating || before.notes != after.notes ||
                before.privacy != after.privacy || before.grindSetting != after.grindSetting ||
                before.grindRpm != after.grindRpm || before.grinderModel != after.grinderModel ||
                before.grinderId != after.grinderId || before.bean != after.bean ||
                dose || before.doseSource != after.doseSource
            return ShotEditEffects(
                annotations = annotations,
                barista = before.barista != after.barista,
                extraction = before.tds != after.tds || before.extractionYield != after.extractionYield,
                tags = before.tags != after.tags,
                bean = bean,
                dose = dose,
            )
        }
    }
}

/**
 * Whether the Decent copy is re-sent: its workflow record carries the rating,
 * notes, grind, grinder, bean, dose, TDS, extraction and both people, but not the privacy, the
 * tags or the next plan (the single saves' rules).
 */
fun decentResend(before: ShotRow, after: ShotRow): Boolean =
    before.rating != after.rating || before.notes != after.notes || before.grindSetting != after.grindSetting ||
        before.grindRpm != after.grindRpm || before.grinderModel != after.grinderModel || before.bean != after.bean ||
        before.doseG != after.doseG || before.tds != after.tds || before.extractionYield != after.extractionYield ||
        before.barista != after.barista || before.drinker != after.drinker

private val tagStrings = ListSerializer(String.serializer())

/** [tags] as Visualizer stores them (core `normalize_tags`); as given should the core refuse. */
fun normalizedTags(tags: List<String>): List<String> = runCatching {
    Json.decodeFromString(tagStrings, coffee.crema.core.normalizeTags(Json.encodeToString(tagStrings, tags)))
}.getOrDefault(tags)
