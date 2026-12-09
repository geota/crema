package coffee.crema.saver

import android.graphics.Bitmap
import android.net.Uri
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.flowOf

internal sealed interface SaverPhoto { val photoTime: Long }
private data class PhotoFrame(val photo: SaverPhoto, val bitmap: Bitmap)

internal fun mixSaverPhotos(folder: List<FolderPhoto>, copies: List<CopiedPhoto>, prefs: SaverPrefs): List<SaverPhoto> =
    (folder.takeIf { prefs.folderOn }.orEmpty() + copies.filter { prefs.enabled(it.source) })
        .sortedByDescending { it.photoTime }

/** A lifecycle-bound, two-image renderer. The caller provides the overlay:
 *  true means a photo is actually visible, false means use the dim clock.
 *  Entering/leaving this component doesn't touch the machine or idle timers.
 */
@Composable
internal fun SaverPhotoBackground(
    controller: SaverController,
    library: SaverLibraryUi,
    fit: Boolean,
    intervalMs: Long,
    reduceMotion: Boolean,
    overlay: @Composable (hasPhoto: Boolean) -> Unit,
) {
    val folder = controller.folder
    val listing by remember(folder, library.prefs.folderOn) { if (library.prefs.folderOn) folder.listings() else flowOf(FolderListing.NotChosen) }.collectAsStateWithLifecycle(FolderListing.NotChosen)
    val authorization by remember(folder, library.prefs.folderOn) {
        if (library.prefs.folderOn) folder.authorization() else flowOf<Uri?>(null)
    }.collectAsStateWithLifecycle(null)
    val authorizedTree = authorization.takeIf { library.prefs.folderOn }
    LaunchedEffect(controller, listing, authorizedTree, library.busy) {
        (listing as? FolderListing.Ready)?.takeIf { it.tree == authorizedTree }?.let(controller::observeFolder)
    }
    val photos = remember(listing, library.copies, library.prefs, authorizedTree) {
        val allowed = (listing as? FolderListing.Ready)?.takeIf { it.tree == authorizedTree }?.photos.orEmpty()
        mixSaverPhotos(allowed, library.copies, library.prefs)
    }
    BoxWithConstraints(Modifier.fillMaxSize().background(Color.Black)) {
        val edge = with(LocalDensity.current) { maxOf(maxWidth, maxHeight).roundToPx() }.coerceIn(1, 2560)
        if (photos.isEmpty()) overlay(false)
        else key(authorizedTree) {
            // A revoked/switched grant disposes both outgoing and incoming
            // frames and cancels the fade, even if copies remain or the next
            // slide would never have decoded a one-photo folder again.
            SaverPhotoPass(controller, photos, edge, fit, intervalMs, reduceMotion, overlay)
        }
    }
}

@Composable
private fun SaverPhotoPass(
    controller: SaverController,
    photos: List<SaverPhoto>,
    edge: Int,
    fit: Boolean,
    intervalMs: Long,
    reduceMotion: Boolean,
    overlay: @Composable (Boolean) -> Unit,
) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val latestPhotos by rememberUpdatedState(photos)
    var shown by remember(controller) { mutableStateOf<PhotoFrame?>(null) }
    var incoming by remember(controller) { mutableStateOf<PhotoFrame?>(null) }
    val blend = remember(controller) { Animatable(1f) }
    LaunchedEffect(controller, edge, intervalMs, reduceMotion, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            val pass = PhotoPass<SaverPhoto>()
            try {
                while (true) {
                    val next = pass.next(latestPhotos) ?: break
                    val current = shown
                    if (current?.photo != next || next.photoTime <= 0) {
                        val bitmap = when (next) {
                            is FolderPhoto -> controller.folder.bitmap(next, edge)
                            is CopiedPhoto -> controller.copied.bitmap(next, edge)
                        }
                        if (next in latestPhotos) controller.markRead(next, bitmap != null)
                        if (bitmap != null && next in latestPhotos) {
                            // Hold exactly old+new throughout the alpha-only fade.
                            // No overlapping transition jobs or bitmap prefetch.
                            incoming = PhotoFrame(next, bitmap)
                            blend.snapTo(if (current == null || reduceMotion) 1f else 0f)
                            if (blend.value < 1f) blend.animateTo(1f, tween(2000, easing = LinearEasing))
                            shown = incoming
                            incoming = null
                        }
                    }
                    delay(intervalMs.coerceAtLeast(10_000))
                }
            } finally {
                shown = null
                incoming = null
            }
        }
    }
    // A removed or unavailable image is never kept visible just because it
    // was decoded earlier. If all sources fail, the caller shows the clock.
    val old = shown?.takeIf { it.photo in photos }
    val next = incoming?.takeIf { it.photo in photos }
    val scale = if (fit) ContentScale.Fit else ContentScale.Crop
    Box(Modifier.fillMaxSize()) {
        old?.let { Image(it.bitmap.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = scale) }
        next?.let {
            Image(it.bitmap.asImageBitmap(), null,
                Modifier.fillMaxSize().graphicsLayer { alpha = if (old == null) 1f else blend.value }, contentScale = scale)
        }
        overlay(old != null || next != null)
    }
}
