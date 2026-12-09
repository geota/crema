package coffee.crema.ui.components

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import coffee.crema.core.ConfirmAction
import coffee.crema.core.DiscardChangesText
import coffee.crema.core.discardChangesTextJson
import kotlinx.serialization.json.Json

/*
 * The unsaved-changes guard every editor shares (#609, #649): the profile,
 * bag, roaster and recipe editors keep a draft until Save, so every other way
 * out (system Back, the back arrow, Cancel, "Discard changes", a tap outside
 * a dialog) goes through one `confirmLeave()`. With nothing to lose it leaves
 * at once; with unsaved edits it asks "Discard unsaved changes?" first, as
 * the web editors do (`web/src/lib/beans/unsaved-guard.ts`).
 *
 * The host's own ways out (a tab change, the remote status chip, a route the
 * app asks for) go through the open editor too, by [LeaveGuard] (#684).
 *
 * `EditorsGuardLeaveTest` fails when an editor screen doesn't use it.
 */

/**
 * The nav host's question to whatever editors are open before it navigates
 * away (#684): [leaveThen] runs `go` at once when none is dirty; otherwise
 * the innermost dirty editor asks "Discard unsaved changes?" first, and `go`
 * runs only after Discard (each editor's own leave runs first). Every
 * [rememberConfirmLeave] registers here while it's composed.
 */
class LeaveGuard {
    private val editors = ArrayList<(go: () -> Unit) -> Unit>()

    internal fun register(ask: (go: () -> Unit) -> Unit) {
        editors += ask
    }

    internal fun unregister(ask: (go: () -> Unit) -> Unit) {
        editors.remove(ask)
    }

    /** Navigate by [go] once every open editor agrees, innermost first. */
    fun leaveThen(go: () -> Unit) = askFrom(editors.toList(), go)

    private fun askFrom(open: List<(go: () -> Unit) -> Unit>, go: () -> Unit) {
        val innermost = open.lastOrNull() ?: return go()
        innermost { askFrom(open.dropLast(1), go) }
    }
}

/** The nav host's [LeaveGuard]; null outside one (a test, a preview). */
val LocalLeaveGuard = staticCompositionLocalOf<LeaveGuard?> { null }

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
 * [guardsHost] registers it with the host's [LeaveGuard], so a tab change
 * asks too; a second question in the same editor (Duplicate's) passes false.
 */
@Composable
fun rememberConfirmLeave(
    dirty: Boolean,
    handleBack: Boolean = true,
    guardsHost: Boolean = true,
    onLeave: () -> Unit,
): () -> Unit {
    var asking by remember { mutableStateOf(false) }
    // Where to go after Discard when the host asked ([LeaveGuard]); null for the editor's own ways out.
    var then by remember { mutableStateOf<(() -> Unit)?>(null) }
    val isDirty by rememberUpdatedState(dirty)
    val leave by rememberUpdatedState(onLeave)
    val confirmLeave: () -> Unit = remember { { then = null; if (isDirty) asking = true else leave() } }
    BackHandler(enabled = handleBack, onBack = confirmLeave)
    val guard = LocalLeaveGuard.current?.takeIf { guardsHost }
    DisposableEffect(guard) {
        val ask: (go: () -> Unit) -> Unit = { go ->
            if (isDirty) {
                then = go
                asking = true
            } else {
                leave()
                go()
            }
        }
        guard?.register(ask)
        onDispose { guard?.unregister(ask) }
    }
    if (asking) {
        val text = remember {
            Json.decodeFromString(DiscardChangesText.serializer(), discardChangesTextJson("null"))
        }
        CremaConfirmDialog(
            title = text.title,
            body = text.body,
            confirmLabel = text.confirmLabel,
            cancelLabel = text.cancelLabel,
            action = ConfirmAction.DiscardChanges,
            onConfirm = {
                asking = false
                val go = then
                then = null
                leave()
                go?.invoke()
            },
            onDismiss = { asking = false; then = null },
        )
    }
    return confirmLeave
}
