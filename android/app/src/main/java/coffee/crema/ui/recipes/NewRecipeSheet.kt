package coffee.crema.ui.recipes

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import coffee.crema.brew.brewMethodPickerPresets
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon

/**
 * New recipe (recipes-unified §5.3; web's `NewRecipeSheet`): By hand first (a
 * method starts a hand brew with one pour), then the drink templates, then a
 * blank recipe. Each opens in the editor for [owner], not saved yet;
 * [onOpened] runs once it has.
 */
@Composable
fun NewRecipeSheet(vm: MainViewModel, owner: String, onClose: () -> Unit, onOpened: () -> Unit = {}) {
    val drinks = remember { vm.recipeDocEdits.templates() }
    val methods = remember { brewMethodPickerPresets().filter { it.id != "espresso" } }
    fun pick(open: () -> Boolean) {
        if (!open()) return
        onClose()
        onOpened()
    }
    val screen = LocalConfiguration.current
    coffee.crema.ui.brewlog.CoversBrew()
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(
            shape = RoundedCornerShape(20.dp), color = MaterialTheme.colorScheme.surface,
            modifier = Modifier.padding(horizontal = 12.dp).widthIn(max = 600.dp).fillMaxWidth().testTag("new-recipe-sheet"),
        ) {
            Column(Modifier.heightIn(max = (screen.screenHeightDp * 0.9f).dp)) {
                Row(Modifier.padding(start = 20.dp, end = 8.dp, top = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("New recipe", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                    IconButton(onClick = onClose) { PhIcon("x", sizeDp = 18, contentDescription = "Close") }
                }
                Column(
                    Modifier.verticalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, bottom = 20.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Group("By hand", "A hand brew with one pour, for this method")
                    Tiles(methods.map { it.label }) { i -> pick { vm.recipeDocEdits.openByHand(owner, methods[i].id) } }
                    Group("Drinks", "They open the editor with your profile in the Shot step")
                    Tiles(drinks.map { it.name }, drinks.map { it.description }) { i -> pick { vm.newRecipeFromTemplate(owner, drinks[i]) } }
                    Group("Blank", null)
                    Tiles(listOf("Start from nothing")) { pick { vm.newRecipeDoc(owner) } }
                }
            }
        }
    }
}

@Composable
private fun Group(title: String, note: String?) = Column(Modifier.padding(top = 8.dp)) {
    Eyebrow(title)
    note?.let { Note(it) }
}

/** The names in rows, [notes] under them: two on a phone, four where they fit. */
@Composable
private fun Tiles(names: List<String>, notes: List<String> = emptyList(), onPick: (Int) -> Unit) {
    val columns = if (LocalConfiguration.current.screenWidthDp >= 600) 4 else 2
    names.indices.chunked(columns).forEach { row ->
        Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            row.forEach { i ->
                Surface(
                    onClick = { onPick(i) },
                    shape = RoundedCornerShape(10.dp),
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.05f),
                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                    modifier = Modifier.weight(1f).fillMaxHeight().heightIn(min = 52.dp),
                ) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.Center) {
                        Text(names[i], style = MaterialTheme.typography.bodyMedium)
                        notes.getOrNull(i)?.let { Note(it) }
                    }
                }
            }
            repeat(columns - row.size) { Box(Modifier.weight(1f)) }
        }
    }
}
