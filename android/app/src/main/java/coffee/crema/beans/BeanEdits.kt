package coffee.crema.beans

import coffee.crema.core.Bean
import coffee.crema.core.BeanMix
import coffee.crema.core.BeanOrigin
import coffee.crema.core.BeanRoastType
import coffee.crema.core.editedRemainingJson
import kotlinx.serialization.builtins.serializer

/** Bag-size quick-pick presets (grams), shared by both bean editors (issue 31). */
val BAG_PRESETS = listOf(113, 227, 250, 340, 454, 1000)

/**
 * The editable bean fields the editor forms collect (tablet `BeanEditScreen` +
 * phone `PhoneBeanEditScreen`) — the raw control state before it is applied onto
 * a [Bean]. Kept as plain values so [applyBeanEdits] stays a pure mapping with
 * the trim / ifBlank / freeze-window semantics in one place.
 */
data class BeanDraft(
    val name: String,
    val roast: Int,
    val mixSel: String,
    val roastTypeSel: String,
    val roasted: String,
    val opened: String,
    val frozen: Boolean,
    val archived: Boolean,
    val decaf: Boolean,
    val pinned: Boolean,
    val bagSize: Double,
    val remaining: Double,
    /** The user set Remaining in this editor: their value stands ([editedRemaining]). */
    val remainingTouched: Boolean,
    val country: String,
    val region: String,
    val farm: String,
    val farmer: String,
    val variety: String,
    val elevation: String,
    val processing: String,
    val harvestTime: String,
    /** The "Grind per grinder" rows (#488); null = the bag has none and the
     *  editor added none (an older bag stays unmigrated). The old grinder and
     *  grind fields are no longer edited: they stay as stored. */
    val grinds: List<coffee.crema.core.BagGrind>?,
    val linkedProfileId: String?,
    val rating: Int,
    val qualityScore: String,
    val tastingNotes: String,
    val placeOfPurchase: String,
    /** Raw text from the cost field — parsed by [applyBeanEdits] via [parseCost]. */
    val cost: String,
    val url: String,
    val notes: String,
    val tags: List<String>,
    /** Visualizer catalogue coffee-bag link (set by a catalogue pick; null = unlinked). */
    val canonicalCoffeeBagId: String? = null,
    /** Visualizer catalogue roaster link of the picked entry (null = unlinked). */
    val canonicalRoasterId: String? = null,
)

/**
 * Everything a bag editor's Save writes beyond [BeanDraft]: the roaster name
 * (and the catalogue roaster it may name), the Active flag, the grinders
 * staged by "Add a grinder", and a typed-but-uncommitted tag. The
 * unsaved-changes guard compares it with the editor as opened (#609).
 */
data class BagEditDraft(
    val bean: BeanDraft,
    val roaster: String,
    val pickedRoaster: coffee.crema.core.CataloguePickRoaster?,
    val active: Boolean,
    val stagedGrinders: List<coffee.crema.core.Grinder>,
    val pendingTag: String,
)

private val remainingJson = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }

/**
 * The bag's `remaining` after a bag-editor edit (core `edited_remaining`,
 * REVIEW-CORE H6), both to show while editing and on Save: a Remaining the
 * user set stands; a new bag, or one with no size before ([base] unsized),
 * starts full; a bag that had a size keeps its remaining (one that ran out
 * stays empty when its size is corrected). [base] is the bag the editor
 * opened on (a new bag's draft has no size). If the core can't answer, the
 * editor's value stands.
 */
fun editedRemaining(
    base: Bean?,
    bagSize: Double,
    remaining: Double,
    remainingTouched: Boolean,
    core: (String) -> String = ::editedRemainingJson,
): Float = runCatching {
    val input = coffee.crema.core.RemainingEdit(base, bagSize.toFloat(), remaining.toFloat(), remainingTouched)
    remainingJson.decodeFromString(Float.serializer(), core(remainingJson.encodeToString(coffee.crema.core.RemainingEdit.serializer(), input)))
}.getOrElse { remaining.toFloat() }

/**
 * Apply the editor [draft] onto [b], returning the updated [Bean] — the
 * field-for-field save mapping both bean editors used to inline verbatim. Blank
 * text fields collapse to null (name/mix keep the prior value instead).
 *
 * Flipping the Frozen switch goes through the core rule ([setBeanFrozen]):
 * unchecking DEFROSTS the bag (stamps `defrostedOn`, keeps `frozenOn`) and
 * re-checking refreezes it, without moving days off roast. [setFrozen] is
 * only called when the switch changed (injectable for JVM tests).
 */
fun applyBeanEdits(
    b: Bean,
    draft: BeanDraft,
    setFrozen: (Bean, Boolean) -> Bean = { bean, frozen -> setBeanFrozen(bean, frozen, System.currentTimeMillis()) },
): Bean {
    val freeze = if (draft.frozen == b.isFrozen) b else setFrozen(b, draft.frozen)
    return applyDraft(b, draft, freeze.frozenOn, freeze.defrostedOn)
}

private fun applyDraft(b: Bean, draft: BeanDraft, frozenOn: String?, defrostedOn: String?): Bean = b.copy(
    name = draft.name.trim().ifBlank { b.name },
    roastLevel = draft.roast.toUByte(),
    mix = BeanMix.entries.firstOrNull { it.string == draft.mixSel } ?: b.mix,
    roastType = draft.roastTypeSel.ifBlank { null }?.let { v -> BeanRoastType.entries.firstOrNull { it.string == v } },
    roastedOn = draft.roasted.ifBlank { null },
    openedOn = draft.opened.ifBlank { null },
    frozenOn = frozenOn,
    defrostedOn = defrostedOn,
    archivedAt = if (draft.archived) (b.archivedAt ?: System.currentTimeMillis()) else null,
    decaf = draft.decaf,
    favourite = draft.pinned,
    bagSize = draft.bagSize.toFloat(),
    remaining = editedRemaining(b, draft.bagSize, draft.remaining, draft.remainingTouched),
    origin = (b.origin ?: BeanOrigin()).copy(
        country = draft.country.ifBlank { null },
        region = draft.region.ifBlank { null },
        farm = draft.farm.ifBlank { null },
        farmer = draft.farmer.ifBlank { null },
        variety = draft.variety.ifBlank { null },
        elevation = draft.elevation.ifBlank { null },
        processing = draft.processing.ifBlank { null },
        harvestTime = draft.harvestTime.ifBlank { null },
    ),
    grinds = draft.grinds ?: b.grinds,
    linkedProfileId = draft.linkedProfileId,
    rating = draft.rating.coerceIn(0, 5).toUByte(),
    qualityScore = draft.qualityScore.trim(),
    tastingNotes = draft.tastingNotes,
    placeOfPurchase = draft.placeOfPurchase.ifBlank { null },
    cost = parseCost(draft.cost),
    url = draft.url.ifBlank { null },
    notes = draft.notes,
    tags = draft.tags.toList().ifEmpty { null },
    canonicalCoffeeBagId = draft.canonicalCoffeeBagId,
    canonicalRoasterId = draft.canonicalRoasterId,
)

/**
 * Parse the cost field's raw text into the stored currency-less number.
 * Tolerates a comma decimal separator (`"12,50"`); blank, non-numeric, or
 * negative input clears the field to null (web editor parity).
 */
fun parseCost(raw: String): Float? =
    raw.trim().replace(',', '.').toFloatOrNull()?.takeIf { it.isFinite() && it >= 0f }

/**
 * The cost field's initial editor text for a stored value — `""` when
 * unrecorded, whole numbers without the trailing `.0`. Always `.`-decimal
 * (Float.toString), so the text round-trips through [parseCost] unchanged.
 */
fun costText(cost: Float?): String = when {
    cost == null -> ""
    cost % 1f == 0f && kotlin.math.abs(cost) < 1e7f -> cost.toLong().toString()
    else -> cost.toString()
}
