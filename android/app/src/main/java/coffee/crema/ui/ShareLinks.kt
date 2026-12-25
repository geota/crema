package coffee.crema.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.net.toUri

/*
 * The Android side of the History menu's cloud rows — kept out of
 * [UploadTargets] so that file stays pure Kotlin and JVM-testable.
 */

/**
 * Share = hand someone the PUBLIC link to an uploaded copy, via the system
 * share sheet (Messages, the forum, …). No-op when the destination has no
 * public link for the shot (see [UploadTarget.shareUrl]).
 */
fun shareUploadedLink(context: Context, target: UploadTarget) {
    val url = target.shareUrl ?: return
    shareText(context, url, "Espresso shot on ${target.name}", "Share ${target.name} link")
}

/**
 * Opens a web page a feed named, untrusted, in a browser. Not in whichever
 * app claims the address: the selector asks for one that opens any https page.
 * False when there is none.
 */
fun openInBrowser(context: Context, url: String): Boolean {
    if (!url.startsWith("https://")) return false
    fun view(uri: Uri) = Intent(Intent.ACTION_VIEW, uri).addCategory(Intent.CATEGORY_BROWSABLE)
    return try {
        context.startActivity(view(url.toUri()).apply { selector = view(Uri.fromParts("https", "", null)) })
        true
    } catch (_: ActivityNotFoundException) { false }
}

/** "View on X" — open the uploaded copy (or the account's history page) in the browser. */
fun openUploadedCopy(context: Context, target: UploadTarget) {
    val url = target.viewUrl ?: return
    try {
        context.startActivity(Intent(Intent.ACTION_VIEW, url.toUri()))
    } catch (_: ActivityNotFoundException) {
        // No browser — nothing sensible to do from a menu row.
    }
}
