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
 * The small sheet around the editor (R11): Save as recipe's Includes, one
 * tick per row the core offers.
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

@Composable
internal fun SmallSheet(onDismiss: () -> Unit, tag: String, content: @Composable () -> Unit) {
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
 * projection: a shot or water step, a tea; #1066), in every recipe card's
 * shape ([coffee.crema.ui.brewlog.RecipeCardLayout]): its hand brew's
 * method and numbers from the core's summary where it has one, its steps,
 * Make it now, and ⋯ with Edit, Duplicate, Share and Delete. A built-in
 * drink (#1488) has its description and credit, and Duplicate to edit and
 * Hide as a built-in hand brew does.
 */
@Composable
fun DocRecipeCard(
    r: coffee.crema.ui.DocRecipe,
    onBrew: () -> Unit = {},
    onDuplicate: () -> Unit = {},
    onDelete: () -> Unit = {},
    onShare: () -> Unit = {},
    /** A hidden built-in (shown under "Show hidden"). */
    isHidden: Boolean = false,
    onSetHidden: (Boolean) -> Unit = {},
    isFavorite: Boolean = false,
    onToggleFavorite: (() -> Unit)? = null,
    phone: Boolean = false,
    onOpen: () -> Unit,
) {
    coffee.crema.ui.brewlog.RecipeCardLayout(
        picked = r.picked,
        method = r.methodId,
        eyebrow = r.methodName,
        badges = { if (r.builtin) coffee.crema.ui.brewlog.RecipeBadge(if (isHidden) "HIDDEN" else "BUILT-IN", primary = false) },
        name = r.name,
        credit = { coffee.crema.ui.brewlog.RecipeCreditLine(r.credit, r.sourceUrl) },
        brewLine = r.brewLine,
        stepChain = r.stepChain,
        notes = { coffee.crema.ui.brewlog.RecipeNotesLine(r.notes, maxLines = 2) },
        onBrew = onBrew,
        isFavorite = isFavorite,
        onToggleFavorite = onToggleFavorite,
        phone = phone,
        modifier = Modifier.testTag("doc-recipe-card"),
        menu = { askDelete ->
            if (r.builtin) listOf(
                coffee.crema.ui.components.OverflowItem("copy", "Duplicate to edit", onDuplicate),
                coffee.crema.ui.components.OverflowItem("share-network", "Share…", onShare),
                if (isHidden) coffee.crema.ui.components.OverflowItem("arrow-counter-clockwise", "Unhide recipe", { onSetHidden(false) })
                else coffee.crema.ui.components.OverflowItem("archive", "Hide recipe", { onSetHidden(true) }),
            ) else listOf(
                coffee.crema.ui.components.OverflowItem("pencil-simple", "Edit", onOpen),
                coffee.crema.ui.components.OverflowItem("copy", "Duplicate", onDuplicate),
                coffee.crema.ui.components.OverflowItem("share-network", "Share…", onShare),
                coffee.crema.ui.components.OverflowItem("trash", "Delete recipe", askDelete, danger = true),
            )
        },
        onDelete = onDelete,
    )
}

/** The Library card of a recipe this build can't read: its name and why, and only Delete. */
@Composable
fun UnusableRecipeCard(r: coffee.crema.ui.UnusableRecipe, onDelete: () -> Unit) {
    coffee.crema.ui.brewlog.RecipeCardLayout(
        picked = null,
        method = null,
        eyebrow = null,
        name = r.name,
        stepChain = r.why,
        onBrew = null,
        modifier = Modifier.testTag("unusable-recipe-card"),
        menu = { askDelete -> listOf(coffee.crema.ui.components.OverflowItem("trash", "Delete recipe", askDelete, danger = true)) },
        onDelete = onDelete,
    )
}
