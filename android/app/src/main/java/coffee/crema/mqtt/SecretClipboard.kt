package coffee.crema.mqtt

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.PersistableBundle
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * A password on the clipboard (#827): marked sensitive, so Android's preview
 * hides it, and cleared after [KEEP_MS] if it is still there. Android shows
 * the clipboard only to the app in front, so if that isn't Crema by then, it
 * is cleared when Crema comes back ([onFront]); if Crema was ended meanwhile,
 * it stays until something else is copied.
 */
class SecretClipboard(context: Context, private val scope: CoroutineScope) {
    private val clipboard = context.getSystemService(ClipboardManager::class.java)
    private var clearing: Job? = null

    /** Past its minute and not seen to be gone yet. */
    private var overdue: String? = null

    fun copy(secret: String) {
        val clip = ClipData.newPlainText(LABEL, secret)
        // EXTRA_IS_SENSITIVE's value, honoured from Android 13.
        clip.description.extras = PersistableBundle().apply { putBoolean(SENSITIVE, true) }
        clipboard.setPrimaryClip(clip)
        overdue = null
        clearing?.cancel()
        clearing = scope.launch {
            delay(KEEP_MS)
            overdue = secret
            clear(secret)
        }
    }

    /** Crema is in front again. */
    fun onFront() {
        val secret = overdue ?: return
        clearing?.cancel()
        clearing = scope.launch { clear(secret) }
    }

    private suspend fun clear(secret: String) {
        // The clipboard is readable a moment after Crema comes to the front, not at once.
        repeat(LOOKS) {
            val shown = clipboard.primaryClipDescription
            if (shown != null) {
                // Another clip is someone else's: not read, not cleared.
                if (shown.label == LABEL && clipboard.primaryClip?.getItemAt(0)?.text?.toString() == secret) clipboard.clearPrimaryClip()
                overdue = null
                return
            }
            delay(LOOK_AGAIN_MS)
        }
    }

    internal companion object {
        const val KEEP_MS = 60_000L
        private const val LABEL = "Crema broker password"
        private const val LOOKS = 10
        private const val LOOK_AGAIN_MS = 500L
        val SENSITIVE: String = if (android.os.Build.VERSION.SDK_INT >= 33) ClipDescription.EXTRA_IS_SENSITIVE else "android.content.extra.IS_SENSITIVE"
    }
}
