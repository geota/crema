package coffee.crema.ui.beans

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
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
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coffee.crema.beans.bagGrindSettingsView
import coffee.crema.beans.editBagGrindSettings
import coffee.crema.core.BagGrindSettingsEdit
import coffee.crema.core.BagGrindSettingsEditFeedRpmInner
import coffee.crema.core.BagGrindSettingsEditGrindRpmInner
import coffee.crema.core.BagGrindSettingsEditLiveInner
import coffee.crema.core.BagGrindSettingsEditPresetInner
import coffee.crema.core.GrinderPreset
import coffee.crema.core.GrinderSettable
import coffee.crema.core.GrinderSyncSettings
import coffee.crema.core.SettableRange
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaFilterDropdown
import coffee.crema.ui.components.CremaTextField
import coffee.crema.ui.components.SortKey
import kotlinx.serialization.json.JsonElement

/*
 * A saved grind's grinder settings in the bag editor, and a recipe's in the
 * recipe editor (#861), (grind-by-weight GW3,
 * as web's BagGrindSettings): Preset, Grind rpm and Feed rpm, shown by what
 * the grinder's model can set, and "Use the grinder's current settings"
 * while that grinder is connected and linked. A bag pick sends them to the
 * grinder (Devices → Grinder's switch), with an Undo on Brew. It edits the
 * draft row only; the editor's Save writes it. What the fields show and what
 * an edit stores are the core's (`bag_grind_settings`): parts left empty
 * aren't sent, a speed is a whole number clamped to the grinder's range, and
 * other keys are kept.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun BagGrindSettings(
    settings: JsonElement?,
    settable: GrinderSettable,
    /** The row grinder's catalogue entry: the core checks edits against it. */
    presetId: String?,
    label: String,
    onChange: (JsonElement?) -> Unit,
    modifier: Modifier = Modifier,
    /** The connected grinder's presets, when it is this row's grinder. */
    presets: List<GrinderPreset>? = null,
    /** This row's grinder is connected and linked: the button reads [live]. */
    canUseLive: Boolean = false,
    /** What this row's grinder is set to now (read at the tap). */
    live: () -> GrinderSyncSettings? = { null },
    /** In line with the bag editor's grinder name; a recipe's starts at the edge. */
    indent: Dp = 40.dp,
) {
    val view = remember(settings, presets) { runCatching { bagGrindSettingsView(settings, presets) }.getOrNull() } ?: return
    /** The core's edit; only a change goes to the draft. */
    fun apply(edit: BagGrindSettingsEdit): JsonElement? {
        val out = runCatching { editBagGrindSettings(settings, edit, presetId, presets) }.getOrNull() ?: return settings
        if (out.changed) onChange(out.settings)
        return out.settings
    }
    FlowRow(
        modifier.padding(start = indent, bottom = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (settable.presets != null) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text("Preset", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                CremaFilterDropdown(
                    icon = "list-bullets",
                    keys = view.choices.map { SortKey(it.value, it.label) },
                    selectedKey = view.selected,
                    onKeyChange = { v -> apply(BagGrindSettingsEdit.Preset(BagGrindSettingsEditPresetInner(v))) },
                    modifier = Modifier.testTag("bag-grind-preset"),
                )
            }
        }
        settable.grindRpm?.let { range ->
            RpmField("Grind rpm", "$label grind rpm", view.grindRpm, range) { text ->
                val next = apply(BagGrindSettingsEdit.GrindRpm(BagGrindSettingsEditGrindRpmInner(text)))
                runCatching { bagGrindSettingsView(next, presets).grindRpm }.getOrNull()
            }
        }
        settable.feedRpm?.let { range ->
            RpmField("Feed rpm", "$label feed rpm", view.feedRpm, range) { text ->
                val next = apply(BagGrindSettingsEdit.FeedRpm(BagGrindSettingsEditFeedRpmInner(text)))
                runCatching { bagGrindSettingsView(next, presets).feedRpm }.getOrNull()
            }
        }
        CremaButton(
            onClick = { live()?.let { apply(BagGrindSettingsEdit.Live(BagGrindSettingsEditLiveInner(it))) } },
            variant = CremaButtonVariant.Text,
            label = "Use the grinder's current settings",
            enabled = canUseLive,
            modifier = Modifier.align(Alignment.Bottom),
        )
    }
}

/**
 * A speed field: committed on Done or when focus leaves; it then shows what
 * the row holds ([commit]'s answer: clamped, or as it was).
 */
@Composable
private fun RpmField(title: String, tag: String, value: UInt?, range: SettableRange, commit: (String) -> UInt?) {
    var text by remember(value) { mutableStateOf(value?.toString().orEmpty()) }
    fun done() {
        text = commit(text)?.toString().orEmpty()
    }
    var focused by remember { mutableStateOf(false) }
    CremaTextField(
        value = text,
        onValueChange = { text = it },
        label = title,
        placeholder = "${range.min}\u2013${range.max}",
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { done() }),
        modifier = Modifier.width(120.dp).testTag(tag).onFocusChanged { f ->
            if (focused && !f.isFocused) done()
            focused = f.isFocused
        },
    )
}
