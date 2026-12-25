package coffee.crema.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.history.ShotRow
import coffee.crema.history.shotExtraction
import coffee.crema.ui.HeatingAmber
import coffee.crema.ui.theme.JetBrainsMono

/** Test tags of the TDS field and the line under it. */
const val SHOT_TDS_TAG = "shot-tds"
const val SHOT_TDS_LINE_TAG = "shot-tds-line"

/** The amber of a warning's text: [HeatingAmber] is too pale on the light theme. */
private val WarningOnLight = Color(0xFF8A5A10)

/**
 * The TDS a refractometer read, and the extraction it gives (#767): plain and
 * empty until typed, on every shot, logged brews too. [stored] is the shot as
 * saved, [shown] as Save would leave it, [text] the draft's TDS as typed (null
 * = not edited). What it says is the core's. Web's `ShotDetail.svelte` is the
 * same.
 */
@Composable
fun ShotTdsField(stored: ShotRow, shown: ShotRow, text: String?, onChange: (String) -> Unit, modifier: Modifier = Modifier) {
    val reading = remember(stored, shown, text) { shotExtraction(stored, shown, text) }
    val colors = MaterialTheme.colorScheme
    val refused = reading.refused
    var focused by remember { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    val value = text ?: reading.tdsField
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Eyebrow("TDS")
            val shape = RoundedCornerShape(8.dp)
            val edge = when {
                refused != null -> colors.error
                focused -> colors.primary
                else -> colors.outlineVariant
            }
            BasicTextField(
                value = value,
                onValueChange = onChange,
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }),
                textStyle = TextStyle(
                    fontFamily = JetBrainsMono,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Medium,
                    textAlign = TextAlign.End,
                    color = colors.onSurface,
                ),
                cursorBrush = SolidColor(colors.primary),
                modifier = Modifier
                    .testTag(SHOT_TDS_TAG)
                    .onFocusChanged { focused = it.isFocused }
                    .semantics {
                        contentDescription = "TDS"
                        if (refused != null) error(refused)
                    },
                decorationBox = { field ->
                    Row(
                        Modifier
                            .clip(shape)
                            .background(colors.surfaceContainerHigh)
                            .border(1.dp, edge, shape)
                            .heightIn(min = 44.dp)
                            .padding(horizontal = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        Box(Modifier.width(50.dp), contentAlignment = Alignment.CenterEnd) {
                            if (value.isEmpty()) {
                                Text("—", fontFamily = JetBrainsMono, fontSize = 15.sp, color = colors.onSurface.copy(alpha = 0.4f), modifier = Modifier.clearAndSetSemantics {})
                            }
                            field()
                        }
                        Text("%", style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant, modifier = Modifier.clearAndSetSemantics {})
                    }
                },
            )
            reading.extracted?.let { extracted ->
                Text(
                    buildAnnotatedString {
                        withStyle(SpanStyle(color = colors.onSurface, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)) { append(extracted) }
                        append(" extracted")
                    },
                    style = MaterialTheme.typography.labelMedium,
                    color = colors.onSurfaceVariant,
                )
            }
        }
        val amber = if (colors.background.luminance() < 0.5f) HeatingAmber else WarningOnLight
        val line = refused?.let { it to colors.error }
            ?: reading.warning?.let { it to amber }
            ?: reading.note?.let { it to colors.onSurfaceVariant }
        if (line != null) {
            Text(
                line.first,
                style = MaterialTheme.typography.labelMedium,
                color = line.second,
                modifier = Modifier.testTag(SHOT_TDS_LINE_TAG).semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
    }
}
