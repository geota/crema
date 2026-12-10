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
class ShotEditSession {
    var draft by mutableStateOf<ShotEditDraft?>(null)
        private set

    /** The shot whose dose stepper is open, if any. */
    var doseEditorFor by mutableStateOf<String?>(null)
        private set

    var generation by mutableIntStateOf(0)
        private set

    fun draftFor(id: String): ShotEditDraft? = draft?.takeIf { it.shotId == id }

    /** Change [id]'s draft by [change]; dropped when [gen] is an older generation. */
    fun edit(id: String, gen: Int = generation, change: (ShotEditDraft) -> ShotEditDraft) {
        if (gen != generation) return
        draft = change(draftFor(id) ?: ShotEditDraft(id))
    }

    fun openDoseEditor(id: String) {
        doseEditorFor = id
    }

    fun editingDose(id: String): Boolean = doseEditorFor == id

    /** Whether Save would change [row] (the net change). */
    fun unsaved(row: ShotRow?): Boolean = row != null && draftFor(row.id)?.changes(row) == true

    /** [row] as Save would leave it: what the detail shows. */
    fun shown(row: ShotRow): ShotRow = draftFor(row.id)?.applyTo(row) ?: row

    /** Drop every pending edit and close the stepper. */
    fun discard() {
        draft = null
        doseEditorFor = null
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
 * ([discard], the confirm-leave's own) and restores; Keep editing leaves the
 * shot held. Without a guard (a preview) the edits go at once.
 */
@androidx.compose.runtime.Composable
fun HoldEditedShot(
    listedId: String?,
    editedId: String?,
    unsaved: Boolean,
    guard: coffee.crema.ui.components.LeaveGuard?,
    discard: () -> Unit,
    hold: (editedId: String) -> (() -> Unit),
) {
    val diverged = unsaved && editedId != null && listedId != editedId
    val holdNow = androidx.compose.runtime.rememberUpdatedState(hold)
    val discardNow = androidx.compose.runtime.rememberUpdatedState(discard)
    androidx.compose.runtime.LaunchedEffect(diverged, listedId) {
        if (!diverged) return@LaunchedEffect
        val restore = holdNow.value(editedId ?: return@LaunchedEffect)
        if (guard == null) {
            discardNow.value()
            restore()
        } else {
            guard.leaveThen(restore)
        }
    }
}
