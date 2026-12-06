package coffee.crema.ui.screens

import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import coffee.crema.core.ButtonAction
import coffee.crema.core.ButtonContext
import coffee.crema.core.ButtonMapEntry
import coffee.crema.core.ScaleCapabilities
import coffee.crema.ui.PRESS_TO_FIND_MS
import coffee.crema.ui.SCALE_BUTTON_ACTIONS
import coffee.crema.ui.SCALE_BUTTON_DIVIDER_BEFORE
import coffee.crema.ui.ScaleButtonPress
import coffee.crema.ui.buttonActionHint
import coffee.crema.ui.buttonActionLabel
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaSettingsRow
import coffee.crema.ui.components.CremaSettingsSelect
import coffee.crema.ui.components.CremaSwitch
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.mainAction
import coffee.crema.ui.scaleButtonTitle
import coffee.crema.ui.storedAction
import kotlinx.coroutines.delay

/*
 * Devices › Scale › "Scale buttons" (ScaleButtons / PhoneScaleButtons boards,
 * scale-buttons.md): what the scale's own buttons do. Shown only when the
 * core says the buttons reach Crema (`ScaleCapabilities.buttons`), never by
 * the model's name. A row per button with its action; a "During a recipe"
 * override per button (default "Same as above" = no Manual entry); a
 * long-press row per button only once long presses are verified; press-to-
 * find; the pill switch; Reset to defaults. The map is per model.
 */

/** The section shows only for a scale whose buttons reach Crema, and whose
 *  model (the map's key) the core named. */
fun showScaleButtonsSection(caps: ScaleCapabilities?, model: String?): Boolean =
    caps?.buttons != null && model != null

/** "Same as above": the recipe override removed (the core's wording, shared
 *  with the web). */
private val sameAsAbove: String by lazy { coffee.crema.core.scaleButtonSameAsAbove() }

/** A row's under-line for a button's main row. */
private fun buttonSub(button: Int, cup: Boolean = true): String = when {
    !cup && button == 1 -> "Starts as Tare: it tares the dose scale."
    !cup -> "Starts as Nothing."
    button == 1 -> "de1app and decaid use it to tare."
    else -> "Starts as Nothing: starting shots from the scale is opt-in."
}

/**
 * The section's rows, for both shells. [phone] picks the bottom-sheet picker
 * (the phone list) over the anchored menu (tablet). The caller draws the
 * surface and the "Scale buttons" eyebrow.
 */
@Composable
fun ScaleButtonsRows(
    model: String,
    caps: ScaleCapabilities,
    map: List<ButtonMapEntry>,
    showFeedback: Boolean,
    lastPress: ScaleButtonPress?,
    phone: Boolean,
    onSet: (button: Int, long: Boolean, context: ButtonContext, action: ButtonAction?) -> Unit,
    onShowFeedback: (Boolean) -> Unit,
    onReset: () -> Unit,
    /** Whose buttons (#665 a4): the dose scale's rows offer only the dose
     *  role's actions and have no recipe override or feedback switch (the
     *  core maps a dose press with no context). */
    role: coffee.crema.core.ScaleRole = coffee.crema.core.ScaleRole.Cup,
) {
    val layout = caps.buttons ?: return
    val cup = role == coffee.crema.core.ScaleRole.Cup
    val actions = coffee.crema.ui.scaleButtonActions(role)
    // Press-to-find: the pressed button's rows light up briefly. A press
    // from before the section opened doesn't.
    val seenSeq = remember { lastPress?.seq }
    var lit by remember { mutableStateOf<Int?>(null) }
    LaunchedEffect(lastPress?.seq) {
        val p = lastPress ?: return@LaunchedEffect
        if (p.seq == seenSeq) return@LaunchedEffect
        lit = p.button
        delay(PRESS_TO_FIND_MS)
        lit = null
    }
    Text(
        if (cup) {
            "What the buttons on this $model do in Crema. Saved for every $model you connect. Press one to find its row."
        } else {
            "What the buttons on this $model do as the dose scale. Saved for every $model you use as the dose scale. Press one to find its row."
        },
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = if (phone) 16.dp else 20.dp, vertical = 8.dp),
    )
    for (button in 1..2) {
        val title = scaleButtonTitle(layout.kind, button)
        LitRows(lit == button, button) {
            val main = map.mainAction(model, button, role = role)
            CremaSettingsRow(title, buttonSub(button, cup)) {
                ActionPicker(
                    title = "$title · press",
                    value = buttonActionLabel(main),
                    options = actions.map { it to buttonActionLabel(it) },
                    selected = main,
                    phone = phone,
                    tag = if (cup) "scale-button-$button" else "dose-button-$button",
                    onPick = { onSet(button, false, ButtonContext.Any, it) },
                )
            }
            if (layout.long_press) {
                val long = map.mainAction(model, button, long = true, role = role)
                CremaSettingsRow("Long press") {
                    ActionPicker(
                        title = "$title · long press",
                        value = buttonActionLabel(long),
                        options = actions.map { it to buttonActionLabel(it) },
                        selected = long,
                        phone = phone,
                        tag = "scale-button-$button-long",
                        onPick = { onSet(button, true, ButtonContext.Any, it) },
                    )
                }
            }
            if (cup) {
            val recipe = map.storedAction(model, button, false, ButtonContext.Manual)
            CremaSettingsRow("During a recipe") {
                ActionPicker(
                    title = "$title · during a recipe",
                    value = recipe?.let(::buttonActionLabel) ?: sameAsAbove,
                    options = listOf<Pair<ButtonAction?, String>>(null to sameAsAbove) +
                        SCALE_BUTTON_ACTIONS.map { it to buttonActionLabel(it) },
                    selected = recipe,
                    phone = phone,
                    tag = "scale-button-$button-recipe",
                    onPick = { onSet(button, false, ButtonContext.Manual, it) },
                )
            }
            }
        }
    }
    if (cup) {
        CremaSettingsRow(
            "Show what a press did",
            "A short note on screen and on every remote. Off: presses still work, quietly.",
        ) { CremaSwitch(showFeedback, onShowFeedback) }
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = if (phone) 8.dp else 12.dp, vertical = 4.dp)) {
        CremaButton(onClick = onReset, variant = CremaButtonVariant.Text, icon = "arrow-counter-clockwise", label = "Reset to defaults")
    }
}

/** A button's rows, lit while it is the one just pressed (press-to-find). */
@Composable
private fun LitRows(lit: Boolean, button: Int, content: @Composable () -> Unit) {
    val bg by animateColorAsState(
        if (lit) MaterialTheme.colorScheme.primary.copy(alpha = 0.12f) else Color.Transparent,
        label = "pressToFind",
    )
    Column(Modifier.fillMaxWidth().background(bg).testTag(if (lit) "scale-button-lit-$button" else "scale-button-rows-$button")) {
        content()
    }
}

/**
 * The action select: an anchored menu on the tablet, a bottom sheet on the
 * phone. [options] are in the picker's order; a divider goes before the
 * scale timer (owner decision 2).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun <T> ActionPicker(
    title: String,
    value: String,
    options: List<Pair<T, String>>,
    selected: T,
    phone: Boolean,
    tag: String,
    onPick: (T) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box(Modifier.testTag(tag)) {
        CremaSettingsSelect(value, onClick = { open = true })
        if (!phone) {
            DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                options.forEach { (option, label) ->
                    if (option == SCALE_BUTTON_DIVIDER_BEFORE) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    DropdownMenuItem(
                        text = {
                            Column {
                                Text(label, style = MaterialTheme.typography.bodyMedium)
                                (option as? ButtonAction)?.let(::buttonActionHint)?.let {
                                    Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                        },
                        trailingIcon = if (option == selected) ({ PhIcon("check", sizeDp = 16, contentDescription = "Selected") }) else null,
                        onClick = { open = false; onPick(option) },
                    )
                }
            }
        }
    }
    if (phone && open) {
        ModalBottomSheet(
            onDismissRequest = { open = false },
            containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        ) {
            Column(Modifier.padding(horizontal = 10.dp).padding(bottom = 16.dp)) {
                Eyebrow(title, Modifier.padding(start = 14.dp, end = 14.dp, top = 4.dp, bottom = 8.dp))
                options.forEach { (option, label) ->
                    if (option == SCALE_BUTTON_DIVIDER_BEFORE) {
                        HorizontalDivider(Modifier.padding(horizontal = 14.dp, vertical = 6.dp), color = MaterialTheme.colorScheme.outlineVariant)
                    }
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .clickable { open = false; onPick(option) }
                            .padding(horizontal = 14.dp, vertical = 13.dp),
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(label, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurface)
                            (option as? ButtonAction)?.let(::buttonActionHint)?.let {
                                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                        if (option == selected) {
                            Spacer(Modifier.width(12.dp))
                            PhIcon("check", sizeDp = 18, tint = MaterialTheme.colorScheme.primary, contentDescription = "Selected")
                        }
                    }
                }
            }
        }
    }
}

/** [ScaleButtonsRows] wired to the view model, or nothing for a scale whose
 *  buttons don't reach Crema. */
@Composable
fun ScaleButtonsSection(vm: coffee.crema.ui.MainViewModel, ui: coffee.crema.ui.MainUiState, phone: Boolean) {
    val caps = ui.scaleCapabilities
    val model = ui.scaleModel
    if (!showScaleButtonsSection(caps, model) || caps == null || model == null) return
    ScaleButtonsRows(
        model = model,
        caps = caps,
        map = ui.scaleButtons,
        showFeedback = ui.showButtonFeedback != false,
        lastPress = ui.scaleButtonPress,
        phone = phone,
        onSet = { button, long, context, action -> vm.setScaleButtonAction(model, button, long, context, action) },
        onShowFeedback = vm::setShowButtonFeedback,
        onReset = { vm.resetScaleButtons(model) },
    )
}

/** The dose scale's [ScaleButtonsRows] (#665 a4): the dose role's map for
 *  its model, under its Devices card's Buttons › Open. */
@Composable
fun DoseScaleButtonsRows(vm: coffee.crema.ui.MainViewModel, ui: coffee.crema.ui.MainUiState, phone: Boolean) {
    val caps = ui.doseScale.caps ?: return
    val model = ui.doseScale.model ?: return
    val role = coffee.crema.core.ScaleRole.Dose
    ScaleButtonsRows(
        model = model,
        caps = caps,
        map = ui.scaleButtons,
        showFeedback = ui.showButtonFeedback != false,
        lastPress = ui.doseScale.lastPress,
        phone = phone,
        onSet = { button, long, context, action -> vm.setScaleButtonAction(model, button, long, context, action, role) },
        onShowFeedback = vm::setShowButtonFeedback,
        onReset = { vm.resetScaleButtons(model, role) },
        role = role,
    )
}
