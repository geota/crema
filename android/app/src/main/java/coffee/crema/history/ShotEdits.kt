package coffee.crema.history

import coffee.crema.core.ShotBean
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json

/*
 * Shot detail's one save model (X43, amended 2026-12-10): every field edit on
 * a shot's detail (rating, notes, next plan, tags, grind and speed, bean,
 * grinder, barista and drinker, privacy, a machine shot's dose, a logged
 * brew's facts) waits in one [ShotEditDraft] until Save, which writes the row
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
    val waterG: Float? = null,
    val yieldG: Float? = null,
    val brewTempC: Float? = null,
    val durationMs: Long? = null,
    val completedAtMs: Long? = null,
) {
    /** [row] with this draft's edits on it; [freshBean] overrides the snapshot taken at edit time. */
    fun applyTo(row: ShotRow, freshBean: Edit<ShotBean?>? = null): ShotRow {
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
        return next
    }

    /** Whether Save would change [row]: the net change, so a dose stepped up and back is none. */
    fun changes(row: ShotRow): Boolean = row.id == shotId && applyTo(row) != row
}

/** What a Save does besides the row write, from the row before and after. */
data class ShotEditEffects(
    /** Mark the uploaded copy's annotations (rating, notes, privacy, grind, grinder, bean, dose). */
    val annotations: Boolean,
    /** Mark the uploaded copy's barista. */
    val barista: Boolean,
    /** The tags changed: mark the net change. */
    val tags: Boolean,
    /** The bag or the dose changed: the bags re-settle. */
    val bean: Boolean,
    val dose: Boolean,
) {
    /** One PATCH to the uploaded copy. */
    val patch: Boolean get() = annotations || barista || tags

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
                tags = before.tags != after.tags,
                bean = bean,
                dose = dose,
            )
        }
    }
}

/**
 * Whether the Decent copy is re-sent: its workflow record carries the rating,
 * notes, grind, grinder, bean, dose and both people, but not the privacy, the
 * tags or the next plan (the single saves' rules).
 */
fun decentResend(before: ShotRow, after: ShotRow): Boolean =
    before.rating != after.rating || before.notes != after.notes || before.grindSetting != after.grindSetting ||
        before.grindRpm != after.grindRpm || before.grinderModel != after.grinderModel || before.bean != after.bean ||
        before.doseG != after.doseG || before.barista != after.barista || before.drinker != after.drinker

private val tagStrings = ListSerializer(String.serializer())

/** [tags] as Visualizer stores them (core `normalize_tags`); as given should the core refuse. */
fun normalizedTags(tags: List<String>): List<String> = runCatching {
    Json.decodeFromString(tagStrings, coffee.crema.core.normalizeTags(Json.encodeToString(tagStrings, tags)))
}.getOrDefault(tags)
