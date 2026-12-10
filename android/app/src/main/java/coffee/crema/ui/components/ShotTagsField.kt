package coffee.crema.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AssistChip
import androidx.compose.material3.InputChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp

/** Test tag on the shot tags field's text input. */
const val SHOT_TAGS_INPUT_TAG = "shot-tags-input"

/**
 * A shot's tags in History's detail (#626, web's `TagInput` there): removable
 * chips over an "Add tag" field, and the tags used on other shots as
 * suggestions (those starting with what's typed, up to six, never one the
 * shot has). Each change saves at once through [onChange] with the whole new
 * list, as web's field does; the caller normalises and syncs it.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ShotTagsField(
    tags: List<String>,
    suggestions: List<String>,
    onChange: (List<String>) -> Unit,
    modifier: Modifier = Modifier,
    /**
     * The text in "Add tag" as it's typed, "" once added: shot detail's
     * draft holds it, so the leave guard sees it and a Save before Done or
     * focus loss keeps it (PR #1014 review 8).
     */
    onTyping: ((String) -> Unit)? = null,
) {
    var input by remember { mutableStateOf("") }
    fun add(raw: String) {
        val added = raw.split(',').map { it.trim() }.filter { it.isNotEmpty() }
            .filter { t -> tags.none { it.equals(t, ignoreCase = true) } }
            .distinctBy { it.lowercase() }
        input = ""
        onTyping?.invoke("")
        if (added.isNotEmpty()) onChange(tags + added)
    }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Eyebrow("Tags")
        if (tags.isNotEmpty()) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                tags.forEach { tag ->
                    InputChip(
                        selected = false,
                        onClick = { onChange(tags - tag) },
                        label = { Text(tag) },
                        trailingIcon = { Text("✕", style = MaterialTheme.typography.labelMedium) },
                    )
                }
            }
        }
        OutlinedTextField(
            value = input,
            onValueChange = {
                input = it
                onTyping?.invoke(it)
            },
            label = { Text("Add tag") },
            singleLine = true,
            modifier = Modifier
                .fillMaxWidth()
                .testTag(SHOT_TAGS_INPUT_TAG)
                .onFocusChanged { if (!it.isFocused && input.isNotBlank()) add(input) },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { add(input) }),
        )
        val typed = input.trim()
        val offered = suggestions
            .filter { s -> tags.none { it.equals(s, ignoreCase = true) } }
            .filter { typed.isEmpty() || it.startsWith(typed, ignoreCase = true) }
            .take(6)
        if (offered.isNotEmpty()) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                offered.forEach { s -> AssistChip(onClick = { add(s) }, label = { Text(s) }) }
            }
        }
    }
}
