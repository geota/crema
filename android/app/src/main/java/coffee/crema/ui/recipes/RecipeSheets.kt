package coffee.crema.ui.recipes

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.Eyebrow

/*
 * The two small sheets around the editor (R11): Save as recipe's Includes
 * (one tick per row the core offers) and a recipe file's import preview
 * (what it brings, what it matched, what this build can't read).
 */

/** Save as recipe's Includes sheet; [onOpened] runs once the recipe is open in the editor. */
@Composable
fun SaveAsRecipeSheet(vm: MainViewModel, onOpened: () -> Unit = {}) {
    val sheet by vm.saveAsRecipe.collectAsStateWithLifecycle()
    val s = sheet ?: return
    val ticks = remember(s) { mutableStateListOf<Boolean>().apply { addAll(s.plan.rows.map { it.defaultTicked }) } }
    SmallSheet(onDismiss = vm::cancelSaveAsRecipe, tag = "recipe-save-as") {
        Eyebrow("Save as recipe")
        Text("Includes", style = MaterialTheme.typography.titleMedium)
        s.plan.rows.forEachIndexed { i, row ->
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().testTag("recipe-save-as-row")) {
                Checkbox(checked = ticks[i], onCheckedChange = { ticks[i] = it })
                Column(Modifier.weight(1f)) {
                    Text(row.label, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold))
                    row.detail?.let { Note(it) }
                }
            }
        }
        if (s.plan.rows.isEmpty()) Note("Nothing here to save as steps; the recipe starts empty.")
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End)) {
            CremaButton(onClick = vm::cancelSaveAsRecipe, variant = CremaButtonVariant.Outlined, label = "Cancel")
            CremaButton(
                onClick = { if (vm.confirmSaveAsRecipe(ticks.toList())) onOpened() },
                label = "Continue",
                modifier = Modifier.testTag("recipe-save-as-continue"),
            )
        }
    }
}

/** A read recipe file, before it's imported. */
@Composable
fun RecipeImportSheet(vm: MainViewModel) {
    val preview by vm.recipeImport.collectAsStateWithLifecycle()
    val p = preview ?: return
    SmallSheet(onDismiss = vm::cancelRecipeImport, tag = "recipe-import") {
        Eyebrow("Import recipe · ${p.format}")
        Text(p.name.ifBlank { "Untitled recipe" }, style = MaterialTheme.typography.titleMedium)
        if (p.needsNewerCrema) Note("This recipe needs a newer Crema.")
        p.clashes.forEach { Note(it) }
        p.matches.forEach { m ->
            Note(
                buildString {
                    append(m.name ?: m.key)
                    append(if (m.matched) " — found here" else if (m.required) " — not found; needed to run" else " — not found")
                },
            )
        }
        if (p.unknownParts.isNotEmpty()) Note("Not brought over: " + p.unknownParts.joinToString(", "))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End)) {
            CremaButton(onClick = vm::cancelRecipeImport, variant = CremaButtonVariant.Outlined, label = "Cancel")
            CremaButton(
                onClick = vm::applyRecipeImport,
                label = "Import",
                enabled = !p.needsNewerCrema,
                modifier = Modifier.testTag("recipe-import-apply"),
            )
        }
    }
}

@Composable
private fun SmallSheet(onDismiss: () -> Unit, tag: String, content: @Composable () -> Unit) {
    Dialog(onDismissRequest = onDismiss) {
        Surface(shape = RoundedCornerShape(20.dp), color = MaterialTheme.colorScheme.surface, modifier = Modifier.widthIn(max = 480.dp).testTag(tag)) {
            Column(
                Modifier.heightIn(max = 600.dp).verticalScroll(rememberScrollState()).padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) { content() }
        }
    }
}

/**
 * A Library card for a recipe only the step editor can show (no legacy
 * projection): Make it now is its primary action, as on every recipe card (#1066),
 * and the card or its pencil opens the editor.
 */
@Composable
fun DocRecipeCard(r: coffee.crema.ui.DocRecipe, onBrew: () -> Unit = {}, onOpen: () -> Unit) {
    coffee.crema.ui.components.CremaCard(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onOpen).testTag("doc-recipe-card"),
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(r.name.ifBlank { "Untitled recipe" }, style = MaterialTheme.typography.titleMedium)
            Note(r.methodText)
            Row(
                Modifier.padding(top = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                CremaButton(
                    onClick = onBrew,
                    modifier = Modifier.weight(1f).testTag("recipe-brew"),
                    icon = coffee.crema.brew.methodIcon(r.method),
                    label = "Make it now",
                )
                androidx.compose.material3.FilledTonalIconButton(onClick = onOpen, modifier = Modifier.testTag("recipe-edit")) {
                    coffee.crema.ui.components.PhIcon("pencil-simple", sizeDp = 18, contentDescription = "Edit recipe")
                }
            }
        }
    }
}
