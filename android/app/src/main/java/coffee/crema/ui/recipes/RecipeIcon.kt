package coffee.crema.ui.recipes

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import coffee.crema.brew.CustomMethods
import coffee.crema.brew.customMethodIcon
import coffee.crema.brew.isCustomMethodId
import coffee.crema.core.RecipeIconDrawing
import coffee.crema.core.RecipeIconGroup
import coffee.crema.core.RecipeIconLayer
import coffee.crema.core.recipeCall
import coffee.crema.ui.coreJson
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.util.concurrent.ConcurrentHashMap

/** Which drawing a [RecipeIcon] shows, for tests. */
internal val RecipeIconName = SemanticsPropertyKey<String>("RecipeIconName")

/** The core's drawing with its paths parsed. */
private class ParsedIcon(val drawing: RecipeIconDrawing) {
    val clip: Path? = drawing.clip?.let(::parsed)
    val layers: List<Pair<RecipeIconLayer, Path>> = drawing.layers.map { it to parsed(it.d) }

    private fun parsed(d: String): Path = PathParser().parsePathString(d).toPath()
}

private val drawn = ConcurrentHashMap<Triple<String?, String?, String?>, ParsedIcon>()

private fun iconOf(picked: String?, method: String?, methodIcon: String?): ParsedIcon =
    drawn.getOrPut(Triple(picked, method, methodIcon)) {
        val input = buildJsonObject {
            put("icon", picked)
            put("method", method)
            put("methodIcon", methodIcon)
        }
        ParsedIcon(coreJson.decodeFromString(RecipeIconDrawing.serializer(), recipeCall("recipe_icon", input.toString())))
    }

/** The icons a person can pick, in the picker's sections (`recipe_icon_choices`). */
internal val recipeIconGroups: List<RecipeIconGroup> by lazy {
    coreJson.decodeFromString(ListSerializer(RecipeIconGroup.serializer()), recipeCall("recipe_icon_choices", "{}"))
}

/** What the editor's Icon row says: the pick's name, or Automatic. A name from a newer Crema has none here. */
internal fun recipeIconWords(picked: String?): String {
    if (picked == null) return "Automatic"
    val name = iconOf(picked, null, null).drawing.name
    return recipeIconGroups.flatMap { it.icons }.firstOrNull { it.name == name }?.label ?: "Not in this version"
}

/**
 * A recipe's own icon (#1229): the one [picked] for it, else its [method]'s
 * brewer, else a cup. The core says which and gives the drawing
 * (`recipe_icon`); this only paints it. A cup fills the icon, a brewer or
 * glyph sits on a soft tile (designs/recipes/icons.html). Web: `RecipeIcon.svelte`.
 */
@Composable
fun RecipeIcon(picked: String?, method: String?, sizeDp: Int, modifier: Modifier = Modifier) {
    val methodIcon = method?.takeIf(::isCustomMethodId)?.let { CustomMethods.find(it) }?.let(::customMethodIcon)
    val icon = remember(picked, method, methodIcon) { iconOf(picked, method, methodIcon) }
    val scheme = MaterialTheme.colorScheme
    val dark = scheme.surface.luminance() < 0.5f
    // The mode hues as the drawing has them, lighter on the dark theme.
    fun paint(color: String): Color = when (color) {
        "ink", "tint" -> scheme.onSurface
        "line" -> scheme.onSurfaceVariant
        "water" -> if (dark) Color(0xFF7DA0CD) else Color(0xFF40618F)
        "steam" -> if (dark) Color(0xFFE06B5B) else Color(0xFFA8402F)
        else -> Color(0xFF000000 or color.removePrefix("#").toLong(16))
    }
    val tile = icon.drawing.tile
    Box(
        modifier
            .size(sizeDp.dp)
            .then(if (tile) Modifier.background(scheme.onSurface.copy(alpha = 0.07f), RoundedCornerShape((sizeDp * 0.28f).dp)) else Modifier)
            .semantics { set(RecipeIconName, icon.drawing.name) },
        contentAlignment = Alignment.Center,
    ) {
        Canvas(Modifier.size((if (tile) sizeDp * 0.62f else sizeDp.toFloat()).dp)) {
            scale(size.width / icon.drawing.size, pivot = Offset.Zero) {
                for ((layer, path) in icon.layers) {
                    val style = layer.width?.let { Stroke(it, cap = StrokeCap.Round, join = StrokeJoin.Round) } ?: Fill
                    val clip = icon.clip.takeIf { layer.clip == true }
                    if (clip == null) {
                        drawPath(path, paint(layer.color), layer.opacity ?: 1f, style)
                    } else {
                        clipPath(clip) { drawPath(path, paint(layer.color), layer.opacity ?: 1f, style) }
                    }
                }
            }
        }
    }
}
