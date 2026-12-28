package coffee.crema.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coffee.crema.core.CupLine
import coffee.crema.core.CupLineAction
import coffee.crema.core.CupLineKind
import coffee.crema.core.CupView
import coffee.crema.core.QuickSaveRecipe
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.brewlog.CoversBrew
import coffee.crema.ui.hasCupChanges
import coffee.crema.ui.quickSaveInput
import coffee.crema.ui.quickSavePlan

/*
 * The "This cup" indicator (#662, the L4 design): a chip in Brew's header
 * that names this cup's one-off changes ("This cup · 40 g · 94 °C", "Set
 * yesterday · …" from an earlier day). Tapping it lists each changed value
 * with ↺, the unsaved grind ("Reset leaves it"), Reset all and Save. Brew's
 * ready card shows the lines for the next cup. The words come from the core
 * (`cup_view`); the same on tablet, phone and a paired remote.
 */

/** The chip and its list; nothing when this cup has no changes. */
@Composable
fun CupChip(view: CupView?, ui: MainUiState, vm: MainViewModel, modifier: Modifier = Modifier, /** In a header's line. */ slim: Boolean = false) {
    val chip = view?.chip ?: return
    var open by remember { mutableStateOf(false) }
    coffee.crema.ui.ClosesForWater(ui) { open = false }
    val plan = ui.quickSavePlan()
    var namePrompt by remember { mutableStateOf(false) }
    Box(modifier) {
        Surface(
            // Its ↺ change this cup too.
            onClick = { vm.openCupEditor { open = true } },
            shape = RoundedCornerShape(50),
            color = MaterialTheme.colorScheme.primary.copy(alpha = 0.10f),
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.45f)),
        ) {
            Text(
                chip,
                modifier = Modifier.padding(horizontal = 12.dp, vertical = if (slim) 1.dp else 4.dp),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.labelLarge.copy(fontStyle = FontStyle.Italic),
                color = MaterialTheme.colorScheme.primary,
            )
        }
        if (open) CoversBrew()
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            Column(Modifier.widthIn(min = 260.dp).padding(horizontal = 12.dp, vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                view.brewItem?.let { item -> CupItemRow(item.label, item.value) { vm.resetBrewDose(item) } }
                view.items.forEach { item -> CupItemRow(item.label, item.value) { vm.resetCupItem(item) } }
                view.milkItems.orEmpty().forEach { item -> CupItemRow(item.label, item.value) { vm.resetCupMilk(item) } }
                view.grindItem?.let { g ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(g, style = MaterialTheme.typography.bodyMedium)
                            Text("Reset leaves it", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        CremaButton(onClick = { open = false; vm.saveBrewGrind() }, variant = CremaButtonVariant.Text, label = "Save")
                    }
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    CremaButton(onClick = { open = false; vm.resetAllCup() }, variant = CremaButtonVariant.Text, label = "Reset all")
                    CremaButton(
                        onClick = {
                            open = false
                            if (plan.needsName) namePrompt = true else vm.quickSave()
                        },
                        variant = CremaButtonVariant.Tonal,
                        enabled = plan.enabled,
                        label = plan.label,
                    )
                }
            }
        }
    }
    if (namePrompt) {
        QuickSaveNameDialog(
            title = "Save a copy",
            seed = plan.copyNameSeed,
            label = savePromptOf(plan).fieldLabel,
            onSave = { name -> namePrompt = false; vm.quickSave(name, savePromptOf(plan)) },
            onDismiss = { namePrompt = false },
        )
    }
}

@Composable
private fun CupItemRow(label: String, value: String, onReset: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        Text(value, style = MaterialTheme.typography.bodyMedium.copy(fontStyle = FontStyle.Italic), color = MaterialTheme.colorScheme.primary)
        CremaIconButton(icon = "arrow-counter-clockwise", onClick = onReset)
    }
}

/**
 * Brew's ready-card lines for the next cup: "Back to 36 g · 93 °C for next
 * cup · Save" after a kept shot, and the unsaved grind with Save. A recipe's
 * Save writes the cup that was made, from its record (#1494); a profile's puts
 * the ended values back as this cup, then saves them.
 */
@Composable
fun CupLines(view: CupView?, ui: MainUiState, vm: MainViewModel, modifier: Modifier = Modifier) {
    val lines = view?.lines.orEmpty()
    var pendingSave by remember { mutableStateOf(false) }
    var namePrompt by remember { mutableStateOf(false) }
    var made by remember { mutableStateOf<QuickSaveRecipe?>(null) }
    val plan = ui.quickSavePlan()
    // The ended values came back as this cup: now Save writes them.
    LaunchedEffect(pendingSave, ui.resolvedCup) {
        if (pendingSave && ui.hasCupChanges()) {
            pendingSave = false
            if (plan.needsName) namePrompt = true else vm.quickSave()
        }
    }
    if (lines.isNotEmpty()) {
        Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
            lines.forEach { line -> CupLineRow(line) {
                val done = if (line.kind == CupLineKind.Grind) null else vm.doneSave()
                when {
                    line.kind == CupLineKind.Grind -> vm.saveBrewGrind()
                    done?.copy == true -> made = done
                    done != null -> vm.saveDone()
                    vm.cupIsRecipes() -> vm.saveDone() // Its cup has gone: says so.
                    // When nothing came back (the window passed), nothing is
                    // saved later on its own (#806 review).
                    else -> { pendingSave = true; vm.undoCupEnd { restored -> if (!restored) pendingSave = false } }
                }
            } }
        }
    }
    if (namePrompt) {
        QuickSaveNameDialog(
            title = "Save a copy",
            seed = plan.copyNameSeed,
            label = savePromptOf(plan).fieldLabel,
            onSave = { name -> namePrompt = false; vm.quickSave(name, savePromptOf(plan)) },
            onDismiss = { namePrompt = false },
        )
    }
    made?.let { recipe ->
        QuickSaveNameDialog(
            title = "Save a copy",
            seed = quickSavePlan(ui.quickSaveInput(recipe)).copyNameSeed,
            label = QuickSavePrompt.RecipeCopy.fieldLabel,
            onSave = { name -> made = null; vm.saveDone(name) },
            onDismiss = { made = null },
        )
    }
}

@Composable
private fun CupLineRow(line: CupLine, onAction: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(line.text, Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        CremaButton(onClick = onAction, variant = CremaButtonVariant.Text, label = if (line.action == CupLineAction.Undo) "Undo" else "Save")
    }
}
