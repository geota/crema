package coffee.crema.ui.recipes

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.brew.methodIcon
import coffee.crema.core.ImportChoice
import coffee.crema.core.ImportRow
import coffee.crema.core.ImportRowKind
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.SheetFrame
import coffee.crema.ui.components.warningColor
import coffee.crema.ui.theme.CremaTheme

/**
 * Import a recipe (recipes-unified §7.3, designs/recipes/model.html screen 3),
 * as on web: what becomes of each thing the file names, before anything is
 * written. The rows and their words are the core's.
 */
@Composable
fun RecipeImportSheet(vm: MainViewModel, wide: Boolean) {
    val preview by vm.recipeImport.collectAsStateWithLifecycle()
    val p = preview ?: return
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    SheetFrame(
        title = "Import recipe",
        wide = wide,
        tag = "recipe-import",
        onClose = vm::cancelRecipeImport,
        foot = {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("Import never loads it on Brew", Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = quiet)
                CremaButton(onClick = vm::cancelRecipeImport, variant = CremaButtonVariant.Outlined, label = "Cancel")
                CremaButton(
                    onClick = vm::applyRecipeImport,
                    label = "Import",
                    enabled = p.settled,
                    modifier = Modifier.testTag("recipe-import-apply"),
                )
            }
        },
    ) {
        Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(
                listOf(p.fileName, p.formatLabel).filter { it.isNotBlank() }.joinToString(" · "),
                Modifier.padding(horizontal = 4.dp).testTag("recipe-import-file"),
                style = MaterialTheme.typography.bodySmall,
                color = quiet,
            )
            Top(p)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Eyebrow("How it matched")
                Text("Nothing is written until you import", style = MaterialTheme.typography.bodySmall, color = quiet)
            }
            Rows(Modifier, p.rows) { MatchRow(it, p.picks, wide, vm::chooseInRecipeImport) }
        }
    }
}

/** The recipe's mark, its name here, and its steps as the library's chain shows them. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Top(p: RecipeImportPreview) {
    val scheme = MaterialTheme.colorScheme
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        Box(Modifier.size(48.dp).background(scheme.surfaceContainerHighest, RoundedCornerShape(12.dp)), contentAlignment = Alignment.Center) {
            PhIcon(methodIcon(p.summary?.method?.takeIf { it.isNotBlank() }), sizeDp = 26, tint = scheme.primary)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(p.name.ifBlank { "Untitled recipe" }, Modifier.testTag("recipe-import-name"), style = MaterialTheme.typography.titleLarge, color = scheme.onSurface)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                p.steps.forEachIndexed { i, kind ->
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                        PhIcon(stepIcon(kind), sizeDp = 14, tint = scheme.onSurfaceVariant)
                        p.summary?.chain?.getOrNull(i)?.text?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant) }
                    }
                }
            }
        }
    }
}

/** One row: what it is, what the file has, and what becomes of it; under each other where it's narrow. */
@Composable
private fun MatchRow(row: ImportRow, picks: Map<String, String?>, wide: Boolean, onPick: (String, String?) -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val quiet = scheme.onSurfaceVariant
    val (icon, tint) = when (row.kind) {
        ImportRowKind.Ok -> "check" to CremaTheme.telemetry.success
        ImportRowKind.New -> "plus" to scheme.onSurface
        ImportRowKind.Warn -> "warning" to warningColor()
        ImportRowKind.Drop -> "x" to quiet
        ImportRowKind.Info -> "info" to quiet
    }
    val small = MaterialTheme.typography.bodySmall
    val ours = if (row.kind == ImportRowKind.Warn) warningColor() else quiet
    Row(
        Modifier.fillMaxWidth().semantics(mergeDescendants = row.choice == null) {}.testTag("recipe-import-row").padding(horizontal = 14.dp, vertical = 11.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        PhIcon(icon, sizeDp = 16, tint = tint)
        Text(row.what, Modifier.width(76.dp), style = small.copy(fontWeight = FontWeight.SemiBold), color = quiet)
        if (wide) {
            Text(row.theirs, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, color = scheme.onSurface)
            row.choice?.let { Choice(it, row.ours, picks, onPick, Modifier.width(210.dp)) }
                ?: Text(row.ours, Modifier.width(210.dp), style = small, color = ours, textAlign = TextAlign.End)
        } else Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(row.theirs, style = MaterialTheme.typography.bodyMedium, color = scheme.onSurface)
            row.choice?.let { Choice(it, row.ours, picks, onPick, Modifier.fillMaxWidth()) } ?: Text(row.ours, style = small, color = ours)
        }
    }
}

/** A row's question [ask] with this library's candidates, where its answer stands. */
@Composable
private fun Choice(choice: ImportChoice, ask: String, picks: Map<String, String?>, onPick: (String, String?) -> Unit, modifier: Modifier) {
    var open by remember { mutableStateOf(false) }
    val amber = warningColor()
    val chosen = if (choice.key !in picks) ask else picks[choice.key].let { id -> choice.options.firstOrNull { it.id == id }?.name ?: choice.none }
    Box(modifier) {
        Row(
            Modifier.fillMaxWidth()
                .border(1.dp, amber, RoundedCornerShape(8.dp))
                .clickable(role = Role.DropdownList) { open = true }
                .testTag("recipe-import-choice")
                .heightIn(min = 48.dp)
                .padding(horizontal = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(chosen, Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = amber)
            PhIcon("caret-down", sizeDp = 14, tint = amber)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            (choice.options.map { it.id to it.name } + (null to choice.none)).forEach { (id, name) ->
                DropdownMenuItem(text = { Text(name) }, onClick = { open = false; onPick(choice.key, id) })
            }
        }
    }
}
