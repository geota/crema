package coffee.crema.ui

import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.DEFAULT_GRIND_SCALE
import coffee.crema.beans.activeGrinder
import coffee.crema.beans.formatGrind
import coffee.crema.beans.grinderNamed
import coffee.crema.beans.isLive
import coffee.crema.beans.savedGrind
import coffee.crema.core.BagGrind
import coffee.crema.core.Bean
import coffee.crema.core.BrewGrindView
import coffee.crema.core.GrindScale
import coffee.crema.core.Grinder

/*
 * What Brew reads of the grinders and the bag grinds (#488): the active
 * grinder and its scale, the bag's saved grind for it, and the unsaved-grind
 * marker (DESIGN.md "Unsaved grind marker"). Pure reads of the state, so the
 * screens and the Save plan agree.
 */

/** The library file this device keeps, from this state: every row, grinders included, and both pointers. */
/** The library as saved and synced: bag tombstones included (#488 review S5). */
internal fun MainUiState.libraryFile(): BeanLibrary = BeanLibrary(beans.withTombstones(), roasters.withTombstones(), activeBeanId, grinders, activeGrinderId, containers.withTombstones())

/** The grinders the pickers list: owned, not archived. */
val MainUiState.liveGrinders: List<Grinder> get() = grinders.filter { it.isLive }

/** Archived grinders (Devices → Grinder "Archived"), not tombstones. */
val MainUiState.archivedGrinders: List<Grinder> get() = grinders.filter { it.archivedAt != null && it.deletedAt == null }

/**
 * The active grinder as Brew shows it: on a remote the hub's, from its
 * snapshot (a remote's library is its own, review F3), else this device's
 * live record. Null = no grinder: the default scale.
 */
fun MainUiState.activeGrinder(): Grinder? =
    mirroredGrinder?.takeIf { it.id == activeGrinderId } ?: grinders.activeGrinder(activeGrinderId)

/**
 * Whether this record is the grinder [id] named [name] (#488 follow-ups 19,
 * 39): the same id and the same name (trimmed, any case). Ids are slugs of
 * the first name, so a grinder renamed since, or another device's grinder
 * of that name, can share an id with a different record. A null [name]
 * (not said) is never the same.
 */
fun Grinder.sameRecord(id: String, name: String?): Boolean =
    this.id == id && name != null && this.name.trim().equals(name.trim(), ignoreCase = true)

/**
 * The grinder this device's own records may name for what Brew shows (#488
 * follow-up 39): on a remote, the hub's active grinder only where this
 * device's library has that same live record, else none (never a dangling
 * hub id); elsewhere the active grinder.
 */
fun MainUiState.ownActiveGrinder(): Grinder? {
    val shown = activeGrinder() ?: return null
    if (mirror == null) return shown
    return grinders.firstOrNull { it.isLive && it.sameRecord(shown.id, shown.name) }
}

/** The scale Brew's grind uses: the active grinder's, else the default 0–20 in 0.1. */
fun MainUiState.activeGrindScale(): GrindScale = activeGrinder()?.scale ?: DEFAULT_GRIND_SCALE

/** The bag on Brew. */
fun MainUiState.activeBag(): Bean? = beans.firstOrNull { it.id == activeBeanId }

/**
 * The bag Brew's grind compares with (#488 S8): on a remote the hub's, from
 * its snapshot ([MainUiState.mirroredBag]: the hub's saved grind for the
 * hub's grinder), never this device's own copy, which isn't synced; none
 * until the hub's snapshot names this bag. Elsewhere [activeBag].
 */
fun MainUiState.grindBag(): Bean? =
    if (mirror != null) mirroredBag?.takeIf { it.id == activeBeanId } else activeBag()

/** The bag's saved grind for the active grinder (the "no grinder" slot with none). */
fun MainUiState.savedGrindForBrew(): BagGrind? = grindBag()?.savedGrind(activeGrinder()?.id)

/** The last [brewGrindView] answer and what it was asked: the screens read it on every recomposition. */
private class GrindViewMemo(val bag: Bean?, val grinder: Grinder?, val grind: String?, val view: BrewGrindView)

@Volatile private var grindViewMemo: GrindViewMemo? = null

/**
 * What Brew's grind is, from the core (`brew_grind_view`, DESIGN "No grind
 * set is its own state"): [BrewGrindView.value] is what the header and strip
 * show and what the shot records (null = not set: "Grind —", no marker, and
 * the first + or − goes to [BrewGrindView.startFromBlank]); the marker and
 * Save's grind part come with it. On a remote, the hub's grinder and grind.
 */
fun MainUiState.brewGrindView(): BrewGrindView {
    val bag = grindBag()
    val grinder = activeGrinder()
    grindViewMemo?.takeIf { it.bag == bag && it.grinder == grinder && it.grind == qcGrind }?.let { return it.view }
    val view = runCatching { coffee.crema.beans.brewGrindView(bag, grinder, qcGrind) }.getOrElse {
        // Never expected (the input is this app's own types); keep Brew drawable.
        val scale = grinder?.scale ?: DEFAULT_GRIND_SCALE
        val value = qcGrind?.trim()?.takeIf { g -> g.isNotEmpty() }
        BrewGrindView(scale = scale, value = value, display = value ?: "—", startFromBlank = minOf(scale.min, scale.max).toDouble())
    }
    grindViewMemo = GrindViewMemo(bag, grinder, qcGrind, view)
    return view
}

/** "Grind 480 μm" or "Grind —": Brew's grind in the header and the phone strip. */
fun BrewGrindView.headerText(): String = "Grind $display"

/** The stepper's blank state ([coffee.crema.ui.components.StepperBlank]): the grind isn't set ("—") or isn't a plain number ("2.1.3"). */
fun BrewGrindView.stepperBlank(): coffee.crema.ui.components.StepperBlank? =
    if (dial != null) null else coffee.crema.ui.components.StepperBlank(value ?: "—", startFromBlank, editText = value)

/** A scale bound or step as Devices and the pickers show it: "999", "0.1". */
fun scaleNumber(v: Float): String = if (v % 1f == 0f) String.format(java.util.Locale.ROOT, "%.0f", v) else v.toString()

/** The Step field's text: "⅓" on a thirds scale (core `counts_in_thirds`, the Fellow Ode), not 0.33333334; else [scaleNumber]. */
fun scaleStepField(scale: GrindScale): String = if (coffee.crema.beans.countsInThirds(scale)) "⅓" else scaleNumber(scale.step)

/** A typed scale field as a number: "0,5" reads 0.5, "⅓" and "1/3" a third (core `grind_number`); null when it isn't one. */
fun scaleFieldNumber(text: String): Float? =
    coffee.crema.beans.grindNumber(text)?.toFloat() ?: text.trim().replace(',', '.').toFloatOrNull()

/**
 * What Devices says about a catalogue preset's scale (#501): "From the X
 * preset" for a verified range, "Typical range — check your dial" for a
 * typical one.
 */
fun presetLabel(entry: coffee.crema.core.CatalogueGrinderInfo): String =
    if (entry.tier == coffee.crema.core.ScaleTier.Typical) "Typical range — check your dial" else "From the ${entry.name} preset"

/**
 * Settings → Connected devices' Grinders line (#488 follow-up 38): Brew's
 * active grinder by name (on a remote, the hub's), never the retired
 * settings `grinderModel`; with none, where grinders live.
 */
fun grindersSettingsLine(activeGrinder: String?): String =
    activeGrinder?.trim()?.takeIf { it.isNotEmpty() }
        ?.let { "Brew uses $it. Your grinders and their grind scales are on Devices." }
        ?: "No grinder on Brew. Your grinders and their grind scales are on Devices."

/** "0–999 μm", or "0–20" with no unit. */
fun scaleRangeText(scale: GrindScale): String =
    "${scaleNumber(scale.min)}–${scaleNumber(scale.max)}" + scale.unit.trim().takeIf { it.isNotEmpty() }?.let { " $it" }.orEmpty()

/**
 * The scale a stored shot's grind is on: its grinder's by id, else, for a
 * row from before grinder ids, the grinder its name names through the core
 * (`grinder_named`, REVIEW-FINAL-2 N6: an old "Niche" shot is on the owned
 * Niche Zero's scale), else the default.
 */
fun shotGrindScale(shot: coffee.crema.history.ShotMeta, grinders: List<Grinder>): GrindScale {
    val id = shot.grinderId
    if (!id.isNullOrEmpty()) return grinders.firstOrNull { it.id == id }?.scale ?: DEFAULT_GRIND_SCALE
    return grinders.grinderNamed(shot.grinderModel)?.scale ?: DEFAULT_GRIND_SCALE
}

/** One grinder row in the Brew pickers (wide header, phone swap section). */
data class GrinderPickRow(val grinder: Grinder, val starred: Boolean, val meta: String)

/**
 * The pickers' rows for [grinders] (the live ones) with bag [bag] selected,
 * from the core (`grinder_pick_rows`, REVIEW-CORE M1: the same lookups a bag
 * pick loads from): "This bag's grinder · saved 14" on the starred one,
 * "Saved 480 μm", or "Nothing saved · last shot 32"; with no bag, the
 * grinder's range.
 */
fun grinderPickRows(grinders: List<Grinder>, bag: Bean?, lastGrinds: List<coffee.crema.core.LastGrind>): List<GrinderPickRow> {
    val rows = coffee.crema.beans.grinderPickRows(grinders, bag, lastGrinds).associateBy { it.grinderId }
    return grinders.map { g ->
        val row = rows[g.id]
        val starred = row?.starred == true
        val meta = when {
            bag == null -> scaleRangeText(g.scale)
            row?.saved != null && starred -> "This bag's grinder · saved ${formatGrind(row.saved, g.scale)}"
            row?.saved != null -> "Saved ${formatGrind(row.saved, g.scale)}"
            row?.lastShot != null -> "Nothing saved · last shot ${formatGrind(row.lastShot, g.scale)}"
            else -> "Nothing saved"
        }
        GrinderPickRow(g, starred, meta)
    }
}

/** The explanation behind the unsaved-grind marker (hover / long-press). */
fun MainUiState.unsavedGrindExplanation(): String? {
    val view = brewGrindView()
    val marker = view.marker ?: return null
    val bag = grindBag() ?: return null
    val grinder = activeGrinder()
    val forGrinder = grinder?.name?.let { " for $it" }.orEmpty()
    val has = marker.saved?.let { "${bag.name} has ${formatGrind(it, view.scale)} saved$forGrinder." } ?: "${bag.name} has no grind saved$forGrinder yet."
    val now = view.display
    return "$has Brew is at $now for the next shot. Save in Quick Controls saves it."
}

/** What the type-or-pick box says under catalogue entry [id] (review 499, #501):
 *  its scale comes with it, a typical range says to check the dial, and one
 *  without a range gets the default scale, set on Devices. */
fun catalogueOfferLine(id: String): String {
    val entry = coffee.crema.beans.grinderCatalogue.firstOrNull { it.id == id }
    return when {
        entry?.scale == null -> "Adds it to your grinders · set its range on Devices"
        entry.tier == coffee.crema.core.ScaleTier.Typical -> "Adds it to your grinders · Typical range — check your dial"
        else -> "Adds it to your grinders, with its scale"
    }
}

/** What the type-or-pick box picked (#488, "Add a grinder: type or pick"). */
sealed interface GrinderPick {
    /** One of the user's grinders. */
    data class Owned(val id: String) : GrinderPick

    /** A catalogue entry: added to the user's grinders with its scale. */
    data class Catalogue(val id: String, val name: String) : GrinderPick

    /** An archived grinder: restored, same id, its bag grinds come back. */
    data class Archived(val id: String) : GrinderPick

    /** "+ Create “text”": a new grinder with the default scale. */
    data class Create(val name: String) : GrinderPick
}

/** The grind stepper's note while the collar sets Brew's grind (follow mode). */
const val FOLLOW_GATE_NOTE = "The grinder's collar sets this. Pause following from Brew's grinder menu."

/**
 * What Brew says about follow mode beside its grind (grinder-ble §5.2):
 * "from grinder" (with "700 rpm" on a variable-speed grinder), "turning…"
 * while the collar moves, "waiting for the grinder", "following paused",
 * "last seen 12:03" while the linked grinder is away; null otherwise.
 */
fun MainUiState.grindFollowNote(): String? {
    // A remote shows the hub's grinder, read-only (grinder-ble §6.2).
    if (mirror != null) return hubGrinderFollowing()?.let { "from $it on ${remoteHubLabel()}" }
    val f = grinderFollow
    return when (f.status) {
        coffee.crema.core.FollowStatus.Following -> buildString {
            append(if (f.moving == true) "turning\u2026" else "from grinder")
            val rpm = f.grind_rpm
            if (rpm != null && coffee.crema.core.grinderHasVariableSpeed(activeGrinder()?.presetId)) append(" \u00b7 $rpm rpm")
        }
        coffee.crema.core.FollowStatus.Waiting -> "waiting for the grinder"
        coffee.crema.core.FollowStatus.Paused -> "following paused"
        coffee.crema.core.FollowStatus.Stale -> grinderFollowStaleSince?.let {
            "last seen " + java.text.SimpleDateFormat("HH:mm", java.util.Locale.getDefault()).format(java.util.Date(it))
        } ?: "grinder away"
        else -> null
    }
}

/** "Grind 480 μm · from grinder": Brew's grind with the follow note. */
fun MainUiState.grindHeaderText(): String =
    brewGrindView().headerText() + (grindFollowNote()?.let { " \u00b7 $it" } ?: "")

/** The live grinder record the "Use ‹grinder›" chip suggests (follow `Suggest`), or null. */
fun MainUiState.followSuggestion(): Grinder? =
    grinderFollow.takeIf { it.status == coffee.crema.core.FollowStatus.Suggest }?.grinder_id
        ?.let { id -> liveGrinders.firstOrNull { it.id == id } }

/** On a remote: the hub's grinder whose collar sets the grind now (the hub
 *  follows it), by name, or null (grinder-ble §6.2, owner decision 5). */
fun MainUiState.hubGrinderFollowing(): String? =
    mirror?.grinder?.takeIf { g -> coffee.crema.core.FollowStatus.entries.any { it.string == g.follow && it.collarSetsGrind() } }
        ?.let { it.grinderName ?: it.model ?: "the grinder" }

/** The collar sets Brew's grind: following, or about to (Waiting: linked and
 *  live, the value not steady yet). The dial is locked, and a remote's
 *  refused, in both (review #558). */
fun coffee.crema.core.FollowStatus.collarSetsGrind(): Boolean =
    this == coffee.crema.core.FollowStatus.Following || this == coffee.crema.core.FollowStatus.Waiting


/**
 * What the connected grinder is set to now (the core's live settings) and
 * the grinder record it is linked to: Brew's Save writes a speed or preset
 * change alone (#1099 review).
 */
data class LinkedGrinderSettings(
    val grinderId: String,
    val settings: coffee.crema.core.GrinderSyncSettings,
)

/** Brew's grind note for a bag pick's grinder apply (grind-by-weight GW3). */
data class GrinderApplyNote(
    /** The core's words, verbatim ("Motto 80 set to 1200 rpm"). */
    val message: String,
    /** Writes are on their way, or wait for the grinder to be idle. */
    val pending: Boolean,
    /** It stopped: shown as a warning. */
    val failed: Boolean,
    /** Undo is offered (something was written, and this isn't an Undo). */
    val canUndo: Boolean,
)

/**
 * The note while the apply belongs to what Brew has selected: the pick's bag
 * and grinder. Another bag or grinder since: nothing (the core dropped it
 * and its Undo). Null with no apply, or a recipe's ([recipeGrinderNote]).
 */
fun MainUiState.grinderApplyNote(): GrinderApplyNote? {
    val view = grinderApply ?: return null
    val pick = grinderApplyFor ?: return null
    if (view.message.isEmpty() || pick.recipeId != null || !hasPick(pick)) return null
    return GrinderApplyNote(
        message = view.message,
        pending = view.status is coffee.crema.core.GrinderApplyStatus.Pending,
        failed = view.status is coffee.crema.core.GrinderApplyStatus.Failed,
        canUndo = view.canUndo,
    )
}
