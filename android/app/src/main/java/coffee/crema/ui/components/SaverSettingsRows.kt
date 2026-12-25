package coffee.crema.ui.components

import android.app.TimePickerDialog
import android.text.format.DateFormat
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.saver.*
import coffee.crema.ui.fmt
import kotlin.math.roundToInt

/** One real settings surface for phone and tablet, separate from X41's timers. */
@Composable
internal fun SaverSettingsRows(controller: SaverController, style: CremaStepperStyle) {
    val library by controller.state.collectAsStateWithLifecycle()
    val p = library.prefs
    val enabled = library.ready && !library.busy
    val context = LocalContext.current
    val edge = maxOf(context.resources.displayMetrics.widthPixels, context.resources.displayMetrics.heightPixels).coerceAtMost(2560)
    var folderToken by rememberSaveable { mutableStateOf<Long?>(null) }
    var deviceToken by rememberSaveable { mutableStateOf<Long?>(null) }
    var googleToken by rememberSaveable { mutableStateOf<Long?>(null) }
    val folderPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) controller.chooseFolder(folderToken, uri)
        folderToken = null
    }
    val devicePicker = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) { uris ->
        if (uris.isNotEmpty()) controller.add(deviceToken, PickedPhotoSource.Device, uris, edge)
        deviceToken = null
    }
    val googlePicker = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) { uris ->
        if (uris.isNotEmpty()) controller.add(googleToken, PickedPhotoSource.GooglePhotos, uris, edge)
        googleToken = null
    }
    var manage by rememberSaveable { mutableStateOf<String?>(null) }
    LaunchedEffect(controller) { controller.refresh() }
    CremaSettingsRow("Background", "Photos stay on this device and are not included in backups.", stacked = true) {
        CremaSegmentedButton(SaverBackground.entries.map { SegOption(it.name, it.name) }, p.background.name,
            { name -> controller.update { it.copy(background = SaverBackground.valueOf(name)) } }, enabled = enabled, fillWidth = true)
    }
    if (p.background == SaverBackground.Photos) {
        val listing = library.folder
        val ready = listing as? FolderListing.Ready
        // Don't keep a decoded settings thumbnail visible after the same
        // read grant that guards the fullscreen saver has been revoked.
        val authorization by remember(controller.folder) { controller.folder.authorization() }.collectAsStateWithLifecycle(null)
        val count = ready?.photos?.size ?: 0
        val title = ready?.name?.let { "On-device folder · $it" } ?: "On-device folder"
        val hint = when (listing) {
            FolderListing.NotChosen -> "Choose a folder under Pictures. New photos appear by themselves."
            FolderListing.Missing -> "Folder not found · Choose again"
            is FolderListing.Ready -> {
                val total = if (listing.total > folderPhotoCap) "Showing the newest ${listing.photos.size} of ${listing.total}" else "$count photos"
                "${if (count == 0) "No photos in ${listing.name}" else total} · stays in sync · checked ${saverClockText(listing.checkedAtMs)}"
            }
        }
        BoxWithConstraints {
            val compact = maxWidth >= 650.dp
            Column {
                CremaSettingsRow(title, hint, stacked = !compact) {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        CremaButton(onClick = {
                            folderToken = controller.pickerToken()
                            if (folderToken != null) folderPicker.launch(null)
                        }, label = if (listing == FolderListing.NotChosen) "Choose folder" else "Change", enabled = enabled, variant = CremaButtonVariant.Outlined)
                        if (listing != FolderListing.NotChosen) {
                            CremaButton(onClick = controller::refresh, label = "Check now", enabled = enabled, variant = CremaButtonVariant.Text)
                            CremaButton(onClick = controller::forgetFolder, label = "Forget", enabled = enabled, variant = CremaButtonVariant.Text)
                            CremaSwitch(p.folderOn, { on -> controller.update { it.copy(folderOn = on) } }, modifier = Modifier.semantics { contentDescription = "Use folder photos" }, enabled = enabled)
                        }
                    }
                }
                for (source in PickedPhotoSource.entries) {
                    val copies = library.copies.filter { it.source == source }
                    val google = source == PickedPhotoSource.GooglePhotos
                    val label = if (google) "Picked from Google Photos" else "Picked from this device"
                    val mb = fmt("%.1f", copies.sumOf { it.bytes } / 1024.0 / 1024.0)
                    val copying = library.copying?.takeIf { it.source == source }
                    val completed = library.completedCopy?.takeIf { it.source == source }
                    val description = "${copies.size} photos · $mb MB in Crema\n" +
                        if (google) "Google Photos in system picker, when available · copied once" else "Copied once · use a folder to stay in sync"
                    CremaSettingsRow(label, description, stacked = !compact || copying != null || completed != null) {
                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            if (copying != null) {
                                Text(if (copying.stopping) "Cancelling…" else "Copying ${copying.result.processed} of ${copying.total}…", style = MaterialTheme.typography.bodySmall)
                                LinearProgressIndicator(progress = { copying.result.processed.toFloat() / copying.total }, modifier = Modifier.fillMaxWidth())
                                CremaButton(onClick = controller::cancelImport, label = "Cancel", enabled = !copying.stopping, variant = CremaButtonVariant.Text)
                            } else {
                                completed?.let { Text(it.result.summary(it.total), style = MaterialTheme.typography.bodySmall) }
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    CremaButton(onClick = {
                                        val token = controller.pickerToken() ?: return@CremaButton
                                        val request = PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)
                                        if (google) { googleToken = token; googlePicker.launch(request) }
                                        else { deviceToken = token; devicePicker.launch(request) }
                                    }, variant = CremaButtonVariant.Outlined, enabled = enabled && library.copies.size < COPIED_PHOTO_CAP && library.copies.sumOf { it.bytes } < COPIED_PHOTO_BYTES, label = "Add photos")
                                    if (copies.isNotEmpty()) {
                                        CremaButton(onClick = { manage = source.name }, label = "Manage", variant = CremaButtonVariant.Text, enabled = enabled)
                                        CremaSwitch(p.enabled(source), { on -> controller.update { it.withSource(source, on) } }, modifier = Modifier.semantics { contentDescription = "Use $label" }, enabled = enabled)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        val carousel = remember(ready, library.copies, p, authorization) {
            mixSaverPhotos(ready?.takeIf { it.tree == authorization }?.photos.orEmpty(), library.copies, p)
        }
        if (carousel.isNotEmpty()) {
            val newCount = carousel.count { it in library.newPhotos }
            val unavailableCount = carousel.count { it in library.unavailable }
            val detail = listOfNotNull("Newest first · only enabled sources",
                "$newCount new".takeIf { newCount > 0 }, "$unavailableCount unavailable".takeIf { unavailableCount > 0 }).joinToString(" · ")
            CremaSettingsRow("Slideshow photos", detail, stacked = true) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(carousel, key = { photo -> when (photo) {
                            is FolderPhoto -> "folder:${photo.documentId}"
                            is CopiedPhoto -> "copy:${photo.id}"
                        } }) { photo ->
                            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                SaverThumbnail(photo, controller, Modifier.size(82.dp), photo in library.newPhotos, photo in library.unavailable)
                                Text(when (photo) {
                                    is FolderPhoto -> "Folder"
                                    is CopiedPhoto -> if (photo.source == PickedPhotoSource.Device) "Device" else "Google Photos"
                                }, style = MaterialTheme.typography.labelSmall)
                            }
                        }
                    }
                    if (newCount > 0) CremaButton(onClick = { controller.acknowledgeNew(carousel.toSet()) }, label = "Mark new photos seen", variant = CremaButtonVariant.Text, enabled = enabled)
                }
            }
        }
        CremaSettingsRow("Photos stored", "${library.copies.size} of $COPIED_PHOTO_CAP · ${fmt("%.1f", library.copies.sumOf { it.bytes } / 1024.0 / 1024.0)} of 150 MB${if (library.busy) " · Working…" else ""}")
        CremaSettingsRow("Every", stacked = true) {
            CremaSegmentedButton(listOf(SegOption("10", "10 s"), SegOption("30", "30 s"), SegOption("60", "1 min"), SegOption("300", "5 min")),
                p.everySeconds.toString(), { seconds -> controller.update { it.copy(everySeconds = seconds.toInt()) } }, fillWidth = true, enabled = enabled)
        }
        CremaSettingsRow("Fit", stacked = true) {
            CremaSegmentedButton(listOf(SegOption("fill", "Fill"), SegOption("fit", "Fit")), if (p.fit) "fit" else "fill",
                { fit -> controller.update { it.copy(fit = fit == "fit") } }, fillWidth = true, enabled = enabled)
        }
        CremaSettingsRow("Photo brightness", stacked = true) {
            CremaStepper(value = p.brightness.toDouble(), unit = "%", step = 5.0, min = 1.0, max = 100.0, fmt = { fmt("%.0f", it) }, style = style,
                onChange = { value -> if (enabled) controller.update { it.copy(brightness = value.roundToInt()) } })
        }
    }
    CremaSettingsRow("Night hours", "Dim clock during the selected hours. After 2 h idle, the saver always falls back to the dim clock.") {
        CremaSwitch(p.nightOn, { on -> controller.update { it.copy(nightOn = on) } }, enabled = enabled)
    }
    if (p.nightOn) {
        CremaSettingsRow("Dim clock between", stacked = true) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                NightTime(p.nightStart, enabled) { minute -> controller.update { it.copy(nightStart = minute) } }
                Text("and")
                NightTime(p.nightEnd, enabled) { minute -> controller.update { it.copy(nightEnd = minute) } }
            }
        }
    }
    CremaSettingsRow("Clock") { CremaSwitch(p.clockOn, { on -> controller.update { it.copy(clockOn = on) } }, enabled = enabled) }
    CremaSettingsRow("Machine") { CremaSwitch(p.machineOn, { on -> controller.update { it.copy(machineOn = on) } }, enabled = enabled) }
    SaverWeatherRow(controller, p, enabled)
    CremaSettingsRow("Beans") { CremaSwitch(p.beansOn, { on -> controller.update { it.copy(beansOn = on) } }, enabled = enabled) }
    CremaSettingsRow("Last shot") { CremaSwitch(p.lastShotOn, { on -> controller.update { it.copy(lastShotOn = on) } }, enabled = enabled) }
    SaverHeadlineRows(controller, library, enabled)
    if (p.background != SaverBackground.Clock) CremaSettingsRow("Overlay corner", "Moves to the opposite corner every 30 min.", stacked = true) {
        var open by remember { mutableStateOf(false) }
        Box {
            CremaSettingsSelect(cornerLabel(p.corner)) { if (enabled) open = true }
            DropdownMenu(open, onDismissRequest = { open = false }) {
                for (corner in SaverCorner.entries) DropdownMenuItem(text = { Text(cornerLabel(corner)) }, onClick = {
                    open = false; controller.update { it.copy(corner = corner) }
                })
            }
        }
    }
    manage?.let { name ->
        val source = PickedPhotoSource.valueOf(name)
        SaverCopyManager(source, library, controller, enabled) { manage = null }
    }
}

@Composable private fun NightTime(minute: Int, enabled: Boolean, onChange: (Int) -> Unit) {
    val context = LocalContext.current
    CremaButton(label = fmt("%02d:%02d", minute / 60, minute % 60), enabled = enabled, variant = CremaButtonVariant.Outlined, onClick = {
        TimePickerDialog(context, { _, hour, min -> onChange(hour * 60 + min) }, minute / 60, minute % 60, DateFormat.is24HourFormat(context)).show()
    })
}

private fun cornerLabel(corner: SaverCorner) = when (corner) {
    SaverCorner.BottomLeft -> "Bottom left"; SaverCorner.BottomRight -> "Bottom right"
    SaverCorner.TopLeft -> "Top left"; SaverCorner.TopRight -> "Top right"
}

@Composable
private fun SaverCopyManager(source: PickedPhotoSource, library: SaverLibraryUi, controller: SaverController, enabled: Boolean, close: () -> Unit) {
    val copies = library.copies.filter { it.source == source }
    var selected by remember(source) { mutableStateOf(emptySet<java.util.UUID>()) }
    val selectedCopies = copies.filter { it.id in selected }.toSet()
    LaunchedEffect(copies) { selected = selected.intersect(copies.map { it.id }.toSet()) }
    val name = if (source == PickedPhotoSource.Device) "This device" else "Google Photos"
    AlertDialog(onDismissRequest = close, title = { Text("$name · ${copies.size} copies") }, text = {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Select Crema’s copies to remove. Your gallery keeps its originals.")
            Text("${fmt("%.1f", copies.sumOf { it.bytes } / 1024.0 / 1024.0)} MB · ${selectedCopies.size} selected", style = MaterialTheme.typography.bodySmall)
            if (copies.isEmpty()) Text("No photos")
            else LazyVerticalGrid(columns = GridCells.Fixed(3), modifier = Modifier.fillMaxWidth().heightIn(max = 370.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                items(copies.size, key = { copies[it].id.toString() }) { index ->
                    val photo = copies[index]
                    val checked = photo.id in selected
                    val shape = RoundedCornerShape(8.dp)
                    Box(Modifier.aspectRatio(1f).clip(shape)
                        .border(2.dp, if (checked) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant, shape)
                        .toggleable(checked, enabled = enabled, role = Role.Checkbox, onValueChange = { on ->
                            selected = if (on) selected + photo.id else selected - photo.id
                        }).semantics { contentDescription = "Photo ${index + 1}" }) {
                        SaverThumbnail(photo, controller, Modifier.matchParentSize(), photo in library.newPhotos, photo in library.unavailable)
                        Checkbox(checked, onCheckedChange = null, enabled = enabled,
                            modifier = Modifier.align(Alignment.TopEnd).background(MaterialTheme.colorScheme.surface.copy(alpha = .85f), RoundedCornerShape(6.dp)))
                    }
                }
            }
        }
    }, dismissButton = { CremaButton(onClick = close, label = "Done", variant = CremaButtonVariant.Text) },
        confirmButton = {
            CremaButton(onClick = {
                controller.remove(selectedCopies)
                selected = emptySet()
            }, label = "Remove ${selectedCopies.size}", enabled = enabled && selectedCopies.isNotEmpty(), variant = CremaButtonVariant.Text, danger = true)
        })
}

@Composable private fun SaverThumbnail(photo: SaverPhoto, controller: SaverController, modifier: Modifier, new: Boolean, unavailable: Boolean) {
    val image by produceState<android.graphics.Bitmap?>(null, photo, controller) {
        value = null
        value = when (photo) {
            is FolderPhoto -> controller.folder.bitmap(photo, 192)
            is CopiedPhoto -> controller.copied.bitmap(photo, 192)
        }
        controller.markRead(photo, value != null)
    }
    Box(modifier.clip(RoundedCornerShape(8.dp)).background(MaterialTheme.colorScheme.surfaceVariant), contentAlignment = Alignment.Center) {
        image?.let { Image(it.asImageBitmap(), "Screensaver photo", Modifier.matchParentSize(), contentScale = ContentScale.Crop) }
            ?: Text("—", color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (new || unavailable) Text(if (unavailable) "Unavailable" else "New", modifier = Modifier.align(Alignment.BottomStart)
            .background(MaterialTheme.colorScheme.surface, RoundedCornerShape(topEnd = 6.dp)).padding(horizontal = 4.dp, vertical = 2.dp),
            color = if (unavailable) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
            style = MaterialTheme.typography.labelSmall)
    }
}
