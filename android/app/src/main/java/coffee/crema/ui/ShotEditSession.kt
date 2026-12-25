package coffee.crema.ui

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import coffee.crema.history.ShotEditDraft
import coffee.crema.history.ShotRow

/**
 * The open shot detail's pending edits (X43, amended 2026-12-10), held by the
 * view model so the phone and tablet details, their leave guards and a
 * rotation or phone↔tablet swap all see the same draft. One shot at a time:
 * a draft for another shot reads as none, and an edit of another shot starts
 * a fresh draft.
 *
 * [generation] counts Saves and Discards. The detail keys its fields on it,
 * so they reset to the saved values, and an edit made for an older
 * generation (a field flushing as it leaves) is dropped.
 */
@Stable
class ShotEditSession(
    /** The row as stored now: a new draft's [ShotEditDraft.base]. */
    private val stored: (String) -> ShotRow? = { null },
) {
    var draft by mutableStateOf<ShotEditDraft?>(null)
        private set

    var generation by mutableIntStateOf(0)
        private set

    /** A Save is running (off the main thread): Save is off until it ends. */
    var saving by mutableStateOf(false)
        internal set

    fun draftFor(id: String): ShotEditDraft? = draft?.takeIf { it.shotId == id }

    /**
     * Change [id]'s draft by [change]; dropped when [gen] is an older
     * generation. A field the change leaves as the draft's base had it goes
     * ([ShotEditDraft.pruned]): stepped away and back is no edit (review 6).
     */
    fun edit(id: String, gen: Int = generation, change: (ShotEditDraft) -> ShotEditDraft) {
        if (gen != generation) return
        val start = draftFor(id) ?: ShotEditDraft(id, base = stored(id))
        draft = change(start).pruned()
    }

    /** Whether the detail holds anything unsaved for [row]: a net change, a refused date or TDS, a tag being typed. */
    fun unsaved(row: ShotRow?): Boolean = row != null && draftFor(row.id)?.unsaved(row) == true

    /** Whether Save can run for [row]: a net change, no refused date or TDS, no Save running. */
    fun saveable(row: ShotRow?): Boolean = !saving && row != null && draftFor(row.id)?.saveable(row) == true

    /** [row] as Save would leave it: what the detail shows (a tag still being typed isn't a chip yet). */
    fun shown(row: ShotRow): ShotRow = draftFor(row.id)?.applyTo(row, typed = false) ?: row

    /**
     * After a refused Save over a newer stored value ([ShotEditDraft.conflicts]):
     * the draft now starts from [row] as stored, so the next Save writes the
     * user's value over it on purpose. Fields now equal to it go.
     */
    fun rebase(row: ShotRow) {
        val d = draftFor(row.id) ?: return
        draft = d.copy(base = row).pruned()
    }

    /**
     * A Save of [saved] finished: the draft goes, unless the user edited on
     * while it ran; then what they edited stays, from the row as stored now.
     * A draft for another shot isn't this Save's and stays: a slow Save of
     * one shot must never drop edits typed on the next (#1082 review).
     */
    fun saved(saved: ShotEditDraft, row: ShotRow?) {
        val now = draft
        if (now == null || now.shotId != saved.shotId) return
        if (now === saved || row == null) {
            discard(saved.shotId)
            return
        }
        draft = now.copy(base = row).pruned().takeIf { it.unsaved(row) }
        if (draft == null) generation++
    }

    /**
     * Drop [id]'s pending edits (Discard changes, or leaving with Discard).
     * A draft for another shot stays.
     */
    fun discard(id: String) {
        if (draft?.shotId != id) return
        draft = null
        generation++
    }
}

/**
 * The shot a list-detail pane shows: the edited one while it has unsaved
 * edits ([unsaved]), whatever the list now selects; else the list's.
 */
fun <T> shotDetailShown(listed: T?, edited: T?, unsaved: Boolean): T? =
    if (unsaved && edited != null) edited else listed

/**
 * The tablet's guard for selection changes that aren't a row tap (X43): a
 * filter that drops the edited shot, a shot opened from elsewhere, a new brew
 * at the top, a delete. When the list's selection ([listedId]) moves off the
 * shot with unsaved edits ([editedId]), [hold] pins the edited shot in the
 * detail and returns how to restore the selection the change asked for; then
 * "Discard unsaved changes?" asks through [guard]. Discard drops the edits
 * ([discard] of the edited shot, the confirm-leave's own) and restores; Keep editing leaves the
 * shot held. Without a guard (a preview) the edits go at once.
 */
@androidx.compose.runtime.Composable
fun HoldEditedShot(
    listedId: String?,
    editedId: String?,
    unsaved: Boolean,
    guard: coffee.crema.ui.components.LeaveGuard?,
    discard: (editedId: String) -> Unit,
    hold: (editedId: String) -> (() -> Unit),
) {
    val diverged = unsaved && editedId != null && listedId != editedId
    val holdNow = androidx.compose.runtime.rememberUpdatedState(hold)
    val discardNow = androidx.compose.runtime.rememberUpdatedState(discard)
    androidx.compose.runtime.LaunchedEffect(diverged, listedId) {
        if (!diverged) return@LaunchedEffect
        val restore = holdNow.value(editedId)
        if (guard == null) {
            discardNow.value(editedId)
            restore()
        } else {
            guard.leaveThen(restore)
        }
    }
}
