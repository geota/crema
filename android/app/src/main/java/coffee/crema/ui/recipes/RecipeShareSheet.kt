package coffee.crema.ui.recipes

import android.content.ClipData
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.core.ContainerShape
import coffee.crema.core.ShareFormat
import coffee.crema.core.ShareItem
import coffee.crema.core.ShareItemKind
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.brew.methodIcon
import coffee.crema.ui.components.ContainerIcon
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaCard
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.SheetFrame
import coffee.crema.ui.phone.MiniProfileSpark
import coffee.crema.ui.shareFile
import coffee.crema.ui.theme.JetBrainsMono
import kotlinx.coroutines.launch

private const val MIME = "application/json"

/**
 * Share a recipe (recipes-unified §7.3, designs/recipes/model.html screen 2),
 * as on web: pick a format, see what goes in the file, then copy, save or
 * share it. The formats and what each file holds are the core's; a format the
 * recipe has no file for is greyed with the reason.
 */
@Composable
fun RecipeShareSheet(ui: MainUiState, vm: MainViewModel, wide: Boolean) {
    val open by vm.recipeShare.collectAsStateWithLifecycle()
    val sharing = open ?: return
    var picked by rememberSaveable { mutableStateOf("crema") }
    var copied by remember(picked) { mutableStateOf(false) }
    val chosen = sharing.sheet.formats.firstOrNull { it.format == picked }
    val file = chosen?.file
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(MIME)) { uri ->
        if (uri != null && file != null) {
            vm.writeTextToUri(uri, file.text)
            vm.closeRecipeShare()
        }
    }
    SheetFrame(
        title = "Share ${sharing.name}",
        wide = wide,
        tag = "recipe-share",
        onClose = vm::closeRecipeShare,
        foot = {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                CremaButton(
                    onClick = {
                        if (file != null) scope.launch {
                            runCatching { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText(file.fileName, file.text))) }
                                .onSuccess { copied = true }
                                .onFailure { vm.notifyUser("Couldn’t copy it. Save the file instead.") }
                        }
                    },
                    variant = CremaButtonVariant.Text,
                    icon = if (copied) "check" else "copy",
                    label = if (copied) "Copied" else "Copy",
                    enabled = file != null,
                    modifier = Modifier.testTag("recipe-share-copy"),
                )
                Spacer(Modifier.weight(1f))
                CremaButton(
                    onClick = { file?.let { save.launch(it.fileName) } },
                    variant = CremaButtonVariant.Outlined,
                    label = "Save file",
                    enabled = file != null,
                    modifier = Modifier.testTag("recipe-share-save"),
                )
                CremaButton(
                    onClick = {
                        if (file != null) {
                            if (shareFile(context, file.fileName, MIME, file.text.toByteArray(), "Share recipe")) vm.closeRecipeShare()
                            else vm.notifyUser("Couldn’t share that recipe.")
                        }
                    },
                    icon = "share-network",
                    label = "Share…",
                    enabled = file != null,
                    modifier = Modifier.testTag("recipe-share-send"),
                )
            }
        },
    ) {
        Column(Modifier.padding(horizontal = 16.dp).padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Head("Format")
            Rows(Modifier.selectableGroup(), sharing.sheet.formats) { FormatRow(it, it.format == picked) { picked = it.format } }
            if (chosen != null && file != null) {
                Column(Modifier.padding(top = 8.dp)) {
                    Head("In the file")
                    Text(
                        file.fileName,
                        style = MaterialTheme.typography.bodySmall.copy(fontFamily = JetBrainsMono),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.testTag("recipe-share-file"),
                    )
                }
                Rows(Modifier, chosen.contents) { ItemRow(it, ui, sharing.method) }
            }
            sharing.sheet.note?.let { note ->
                Row(Modifier.padding(horizontal = 4.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    PhIcon("info", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

@Composable
private fun Head(text: String) =
    Text(text, style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold), color = MaterialTheme.colorScheme.onSurface)

/** A bordered group with a line between its rows. */
@Composable
internal fun <T> Rows(modifier: Modifier, rows: List<T>, row: @Composable (T) -> Unit) {
    CremaCard(modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp)) {
        Column {
            rows.forEachIndexed { i, it ->
                if (i > 0) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                row(it)
            }
        }
    }
}

@Composable
private fun FormatRow(format: ShareFormat, selected: Boolean, onPick: () -> Unit) {
    val on = format.file != null
    val scheme = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth()
            .selectable(selected = selected, enabled = on, role = Role.RadioButton, onClick = onPick)
            .testTag("recipe-share-format-${format.format}")
            .heightIn(min = 48.dp)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        RadioButton(selected = selected, onClick = null, enabled = on)
        Column(Modifier.weight(1f)) {
            Text(
                format.label,
                style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold),
                color = if (on) scheme.onSurface else scheme.onSurfaceVariant,
            )
            Text(format.detail, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun ItemRow(item: ShareItem, ui: MainUiState, method: String?) {
    val scheme = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().testTag("recipe-share-item").padding(horizontal = 14.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(Modifier.size(width = 30.dp, height = 20.dp), contentAlignment = Alignment.Center) {
            when (item.kind) {
                ShareItemKind.Recipe -> PhIcon(methodIcon(method), sizeDp = 18, tint = scheme.onSurfaceVariant)
                ShareItemKind.Profile -> ui.profiles.firstOrNull { it.id == item.id }
                    ?.let { MiniProfileSpark(it, active = false, modifier = Modifier.fillMaxSize().padding(vertical = 2.dp)) }
                ShareItemKind.Coffee -> PhIcon("coffee-bean", sizeDp = 18, tint = scheme.onSurfaceVariant)
                ShareItemKind.Container ->
                    ContainerIcon(ui.containers.firstOrNull { it.id == item.id }?.shape ?: ContainerShape.Cup, 20.dp, scheme.onSurfaceVariant)
                ShareItemKind.Grinder -> PhIcon("funnel", sizeDp = 18, tint = scheme.onSurfaceVariant)
                ShareItemKind.LeftOut -> PhIcon("minus-circle", sizeDp = 18, tint = scheme.onSurfaceVariant)
            }
        }
        // What is left out can be a long list: there the words get the room.
        val out = item.kind == ShareItemKind.LeftOut
        Text(item.title, if (out) Modifier else Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, color = scheme.onSurface)
        Text(
            item.detail,
            if (out) Modifier.weight(1f) else Modifier.widthIn(max = 150.dp),
            style = MaterialTheme.typography.bodySmall,
            color = scheme.onSurfaceVariant,
            textAlign = TextAlign.End,
        )
    }
}
