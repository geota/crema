package coffee.crema.ui.components

import coffee.crema.core.ConfirmAction
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue

/*
 * The unsaved-changes guard every editor shares (#609, #649): the profile,
 * bag, roaster and recipe editors keep a draft until Save, so every other way
 * out (system Back, the back arrow, Cancel, "Discard changes", a tap outside
 * a dialog) goes through one `confirmLeave()`. With nothing to lose it leaves
 * at once; with unsaved edits it asks "Discard unsaved changes?" first, as
 * the web editors do (`web/src/lib/beans/unsaved-guard.ts`).
 *
 * `EditorsGuardLeaveTest` fails when an editor screen doesn't use it.
 */

/** The question an editor asks before its draft is dropped (web's `DISCARD_CHANGES`). */
const val DISCARD_CHANGES_TITLE = "Discard unsaved changes?"

/** The confirm button of [DISCARD_CHANGES_TITLE]. */
const val DISCARD_CHANGES_CONFIRM = "Discard"

/**
 * The one dirty rule: an editor has unsaved changes when its draft, as a
 * value, differs from the draft it opened with. Drafts are data classes (and
 * lists of them), so this is field-by-field equality.
 */
fun <T> draftChanged(opened: T, current: T): Boolean = opened != current

/**
 * Whether [draft] differs from the draft this editor opened with: the first
 * [draft] seen for [key] (the edited row's id) is the opened one.
 */
@Composable
fun <T> rememberDirty(key: Any?, draft: T): Boolean {
    val opened = remember(key) { draft }
    return draftChanged(opened, draft)
}

/**
 * The editor's one way out. Returns `confirmLeave`: it runs [onLeave] at once
 * when the editor isn't [dirty], and after a confirmed "Discard" when it is.
 * Save leaves through [onLeave] directly, never through this.
 *
 * [handleBack] registers system Back too; an editor in a `Dialog` passes
 * false and routes the dialog's `onDismissRequest` to `confirmLeave` instead.
 */
@Composable
fun rememberConfirmLeave(dirty: Boolean, handleBack: Boolean = true, onLeave: () -> Unit): () -> Unit {
    var asking by remember { mutableStateOf(false) }
    val isDirty by rememberUpdatedState(dirty)
    val leave by rememberUpdatedState(onLeave)
    val confirmLeave: () -> Unit = remember { { if (isDirty) asking = true else leave() } }
    BackHandler(enabled = handleBack, onBack = confirmLeave)
    if (asking) {
        CremaConfirmDialog(
            title = DISCARD_CHANGES_TITLE,
            body = "Your edits haven't been saved.",
            confirmLabel = DISCARD_CHANGES_CONFIRM,
            action = ConfirmAction.DiscardChanges,
            onConfirm = { asking = false; leave() },
            onDismiss = { asking = false },
        )
    }
    return confirmLeave
}
