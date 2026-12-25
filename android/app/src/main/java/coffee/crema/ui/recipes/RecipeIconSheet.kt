package coffee.crema.ui.recipes

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import coffee.crema.brew.methodLabel
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.SheetFrame

/**
 * The icon picker (#1378, designs/recipes/icons.html screen 2), as on web:
 * Automatic first, then the core's cups, brewers and glyphs, and a preview at
 * the sizes it is used at. A pick applies at once; Automatic clears it.
 */
@Composable
internal fun RecipeIconSheet(name: String, picked: String?, method: String?, wide: Boolean, onPick: (String?) -> Unit, onClose: () -> Unit) {
    SheetFrame(
        title = "Icon for $name",
        wide = wide,
        tag = "recipe-icon-sheet",
        onClose = onClose,
        foot = {
            Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), horizontalArrangement = Arrangement.End) {
                CremaButton(onClick = onClose, label = "Done", modifier = Modifier.testTag("recipe-icon-done"))
            }
        },
    ) {
        Column(Modifier.padding(horizontal = 16.dp).padding(top = 8.dp).selectableGroup(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(
                Modifier.fillMaxWidth().option(picked == null, "auto") { onPick(null) }.padding(horizontal = 14.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                RecipeIcon(null, method, 56)
                Column(Modifier.weight(1f)) {
                    Title("Automatic")
                    Note(
                        if (method != null) "From the hand brew's method (${methodLabel(method)}). It follows the method when you change it."
                        else "A cup. With a hand brew, it follows the method.",
                    )
                }
            }
            recipeIconGroups.forEach { g ->
                Column(Modifier.padding(top = 6.dp)) {
                    Title(g.title)
                    Note(g.sub)
                }
                val columns = if (wide) 6 else 4
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    g.icons.chunked(columns).forEach { row ->
                        Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            row.forEach { c ->
                                Column(
                                    Modifier.weight(1f).fillMaxHeight().option(picked == c.name, c.name) { onPick(c.name) }.padding(horizontal = 4.dp, vertical = 10.dp),
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                    verticalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    RecipeIcon(c.name, null, 34)
                                    Text(c.label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
                                }
                            }
                            repeat(columns - row.size) { Spacer(Modifier.weight(1f)) }
                        }
                    }
                }
            }
            Preview(picked, method)
        }
    }
}

/** One choice: a tile, its border in copper when it is the current one. */
@Composable
private fun Modifier.option(on: Boolean, tag: String, onClick: () -> Unit): Modifier {
    val shape = RoundedCornerShape(14.dp)
    val scheme = MaterialTheme.colorScheme
    return clip(shape)
        .border(if (on) BorderStroke(2.dp, scheme.primary) else BorderStroke(1.dp, scheme.outlineVariant), shape)
        .selectable(selected = on, role = Role.RadioButton, onClick = onClick)
        .testTag("recipe-icon-$tag")
}

@Composable
private fun Title(text: String) =
    Text(text, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold), color = MaterialTheme.colorScheme.onSurface)

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Preview(picked: String?, method: String?) {
    FlowRow(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.035f), RoundedCornerShape(14.dp))
            .padding(horizontal = 14.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(18.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        for ((where, size) in listOf("In the picker" to 32, "On the strip" to 26, "In History" to 28)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Note(where)
                RecipeIcon(picked, method, size)
            }
        }
    }
}
