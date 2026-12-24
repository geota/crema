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
 * hides it, and cleared after [KEEP_MS] if it is still there. While another
 * app is in front Android doesn't show Crema the clipboard, so it looks again
 * until it can.
 */
class SecretClipboard(context: Context, private val scope: CoroutineScope) {
    private val clipboard = context.getSystemService(ClipboardManager::class.java)
    private var clearing: Job? = null

    fun copy(secret: String) {
        val clip = ClipData.newPlainText("Crema broker password", secret)
        // EXTRA_IS_SENSITIVE's value, honoured from Android 13.
        clip.description.extras = PersistableBundle().apply { putBoolean(SENSITIVE, true) }
        clipboard.setPrimaryClip(clip)
        clearing?.cancel()
        clearing = scope.launch {
            delay(KEEP_MS)
            repeat(LOOKS) {
                val now = clipboard.primaryClip
                if (now != null) {
                    if (now.itemCount > 0 && now.getItemAt(0).text?.toString() == secret) clipboard.clearPrimaryClip()
                    return@launch
                }
                delay(LOOK_AGAIN_MS)
            }
        }
    }

    internal companion object {
        const val KEEP_MS = 60_000L
        private const val LOOK_AGAIN_MS = 5_000L

        /** Ten minutes' worth. */
        private const val LOOKS = 120
        val SENSITIVE: String = if (android.os.Build.VERSION.SDK_INT >= 33) ClipDescription.EXTRA_IS_SENSITIVE else "android.content.extra.IS_SENSITIVE"
    }
}
