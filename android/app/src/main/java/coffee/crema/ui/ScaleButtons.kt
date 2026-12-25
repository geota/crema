package coffee.crema.ui

import coffee.crema.core.ButtonAction
import coffee.crema.core.ButtonContext
import coffee.crema.core.ButtonKind
import coffee.crema.core.ButtonMapEntry
import coffee.crema.core.ButtonOutcome
import coffee.crema.core.ButtonRefusal
import coffee.crema.core.EventScaleButtonActionInner
import coffee.crema.core.ScaleRole

/*
 * Scale buttons (scale-buttons.md, #672), the shell half: the pill a press
 * drops from the top, and the map's editing rules for Devices › Scale. The
 * core decodes, debounces, looks up and dispatches each press and words the
 * pill's title (`Event.ScaleButtonAction.message`); the shell only decides
 * whether and how to show it.
 */

/** What the pill's one button does. */
enum class ScaleButtonPillAction(val label: String) {
    /** Open Devices › Scale ("Set up"): the first unmapped press per model. */
    SetUp("Set up"),
    /** Wake the DE1: a press refused because it sleeps. */
    Wake("Wake"),
}

/** How the pill reads: the action ran, was refused, or the button has nothing. */
enum class ScaleButtonPillTone { Done, Refused, Unmapped }

/**
 * The scale-button pill on screen. [seq] tells two with the same text apart,
 * so the newest replaces the last and restarts its clock.
 */
data class ScaleButtonPill(
    val seq: Long,
    /** The core's sentence ("Tared", "The DE1 is asleep"). */
    val title: String,
    /** Which button ("square button", "O long press"). */
    val detail: String,
    val tone: ScaleButtonPillTone,
    val action: ScaleButtonPillAction? = null,
    /** The scale model a [ScaleButtonPillAction.SetUp] opens. */
    val model: String? = null,
) {
    /** 2.5 s, or 6 s with a button to reach (ButtonToasts board): the core's
     *  `button_pill_ms`, shared with the web. */
    val durationMs: Long get() = coffee.crema.core.scaleButtonPillMs(action != null).toLong()
}

/** A press of the scale's button, for press-to-find and the rail dot. */
data class ScaleButtonPress(val button: Int, val seq: Long)

/** How long the pressed button's settings row stays lit (press-to-find). */
internal const val PRESS_TO_FIND_MS = 1_500L

/** A button's short name: "circle", "square", "O", "[]". */
fun scaleButtonName(kind: ButtonKind?, button: Int): String = when {
    kind == ButtonKind.OSquare && button == 1 -> "O"
    kind == ButtonKind.OSquare -> "[]"
    button == 1 -> "circle"
    else -> "square"
}

/** A button's settings-row title: "Circle", "Square", "O button", "[ ] button". */
fun scaleButtonTitle(kind: ButtonKind?, button: Int): String = when {
    kind == ButtonKind.OSquare && button == 1 -> "O button"
    kind == ButtonKind.OSquare -> "[ ] button"
    button == 1 -> "Circle"
    else -> "Square"
}

/** The pill's detail line: "square button", "O long press". */
internal fun scaleButtonDetail(kind: ButtonKind?, button: Int, long: Boolean): String =
    scaleButtonName(kind, button) + if (long) " long press" else " button"

/** The activity log's line for a press's outcome. */
internal fun scaleButtonLogLine(a: EventScaleButtonActionInner, kind: ButtonKind?): String {
    val outcome = when (val o = a.outcome) {
        ButtonOutcome.Done -> "done"
        ButtonOutcome.Unmapped -> "not set up"
        is ButtonOutcome.Refused -> "refused (${refusalName(o.details.reason)})"
    }
    return "Scale button: ${scaleButtonDetail(kind, a.button.toInt(), a.long)} → " +
        "${buttonActionLabel(a.action)}: $outcome" + (a.message?.let { " — $it" } ?: "")
}

/**
 * Whether the remotes hear about a press (#700): only one that started or
 * stopped the machine, or woke it or put it to sleep. A tare, the scale's
 * timer, a recipe's Next step, a refusal and an unmapped button matter only
 * to whoever stands at the scale.
 */
internal fun tellsRemotes(a: EventScaleButtonActionInner): Boolean =
    a.outcome == ButtonOutcome.Done && when (a.action) {
        ButtonAction.StartStopShot, ButtonAction.StopRunning, ButtonAction.WakeSleep -> true
        ButtonAction.Tare, ButtonAction.NextStep, ButtonAction.ScaleTimer, ButtonAction.Nothing -> false
    }

private fun refusalName(r: ButtonRefusal): String = when (r) {
    is ButtonRefusal.Start -> "start: ${r.details.refusal}"
    else -> r::class.simpleName ?: "refused"
}

/**
 * The pill for a press, or null when none shows: the core said nothing
 * ([EventScaleButtonActionInner.message] null, a stored Nothing), the
 * screensaver is up (a press shows nothing there), or "Show what a press did"
 * is off. An unmapped press offers "Set up" the first time per [model]
 * ([nudged] holds the models already offered); a press refused because the
 * DE1 sleeps offers "Wake".
 */
internal fun scaleButtonPill(
    a: EventScaleButtonActionInner,
    model: String?,
    kind: ButtonKind?,
    feedbackOn: Boolean,
    saverVisible: Boolean,
    nudged: Collection<String>,
    seq: Long,
): ScaleButtonPill? {
    val title = a.message ?: return null
    if (saverVisible || !feedbackOn) return null
    val outcome = a.outcome
    val (tone, action) = when (outcome) {
        ButtonOutcome.Done -> ScaleButtonPillTone.Done to null
        ButtonOutcome.Unmapped -> ScaleButtonPillTone.Unmapped to
            ScaleButtonPillAction.SetUp.takeIf { model != null && model !in nudged }
        is ButtonOutcome.Refused -> ScaleButtonPillTone.Refused to
            ScaleButtonPillAction.Wake.takeIf { outcome.details.reason == ButtonRefusal.Asleep }
    }
    return ScaleButtonPill(
        seq = seq,
        title = title,
        detail = scaleButtonDetail(kind, a.button.toInt(), a.long),
        tone = tone,
        action = action,
        model = model.takeIf { action == ScaleButtonPillAction.SetUp },
    )
}

// ── The map (Devices › Scale) ────────────────────────────────────────────────

/** The picker's order (owner decision 2); a divider goes before [ButtonAction.ScaleTimer]. */
val SCALE_BUTTON_ACTIONS: List<ButtonAction> = listOf(
    ButtonAction.Tare,
    ButtonAction.StartStopShot,
    ButtonAction.StopRunning,
    ButtonAction.NextStep,
    ButtonAction.ScaleTimer,
    ButtonAction.WakeSleep,
    ButtonAction.Nothing,
)

/** The picker's divider sits above this action. */
val SCALE_BUTTON_DIVIDER_BEFORE: ButtonAction = ButtonAction.ScaleTimer

fun buttonActionLabel(a: ButtonAction): String = when (a) {
    ButtonAction.Tare -> "Tare"
    ButtonAction.StartStopShot -> "Start / stop shot"
    ButtonAction.StopRunning -> "Stop what’s running"
    ButtonAction.NextStep -> "Next step"
    ButtonAction.ScaleTimer -> "Scale timer start / stop"
    ButtonAction.WakeSleep -> "Wake / sleep DE1"
    ButtonAction.Nothing -> "Nothing"
}

/** The picker's hint under an action, or null. */
fun buttonActionHint(a: ButtonAction): String? = when (a) {
    ButtonAction.StartStopShot -> "Starts only when the DE1 is awake and idle."
    ButtonAction.StopRunning -> "Shot, steam, hot water or flush. Never starts anything."
    ButtonAction.NextStep -> "Recipes only."
    ButtonAction.ScaleTimer -> "The scale’s own timer, as de1app does."
    else -> null
}

/** The default for a press with no entry: circle / O = Tare, square / [] =
 *  Nothing, every long press Nothing (the core's `default_button_action`). */
fun defaultButtonAction(button: Int, long: Boolean): ButtonAction =
    if (button == 1 && !long) ButtonAction.Tare else ButtonAction.Nothing

private fun ButtonMapEntry.matches(model: String, button: Int, long: Boolean, context: ButtonContext, role: ScaleRole) =
    this.model == model && (this.role ?: ScaleRole.Cup) == role && this.button.toInt() == button &&
        (this.long ?: false) == long && (this.context ?: ButtonContext.Any) == context

/** The stored action for this key, or null when none is stored. */
fun List<ButtonMapEntry>.storedAction(
    model: String,
    button: Int,
    long: Boolean,
    context: ButtonContext,
    role: ScaleRole = ScaleRole.Cup,
): ButtonAction? = lastOrNull { it.matches(model, button, long, context, role) }?.action

/** What the main row shows: the stored action, else the default. */
fun List<ButtonMapEntry>.mainAction(model: String, button: Int, long: Boolean = false, role: ScaleRole = ScaleRole.Cup): ButtonAction =
    storedAction(model, button, long, ButtonContext.Any, role) ?: defaultButtonAction(button, long)

/** The actions a [role]'s buttons may be set to, in the picker's order: the
 *  core's `button_actions_for` (the dose scale never gets the shot's start or
 *  stop, Next step or the shot timer, #664). */
fun scaleButtonActions(role: ScaleRole): List<ButtonAction> =
    if (role == ScaleRole.Cup) SCALE_BUTTON_ACTIONS else DOSE_BUTTON_ACTIONS

private val DOSE_BUTTON_ACTIONS: List<ButtonAction> by lazy {
    val offered = runCatching {
        kotlinx.serialization.json.Json.decodeFromString(
            kotlinx.serialization.builtins.ListSerializer(ButtonAction.serializer()),
            coffee.crema.core.buttonActionsForJson("{\"role\":\"dose\"}"),
        ).toSet()
    }.getOrDefault(setOf(ButtonAction.Tare, ButtonAction.WakeSleep, ButtonAction.Nothing))
    SCALE_BUTTON_ACTIONS.filter { it in offered }
}

/**
 * This map with [action] stored for the key, replacing any entry for it; a
 * null [action] removes it (the "During a recipe" row's "Same as above").
 */
fun List<ButtonMapEntry>.withAction(
    model: String,
    button: Int,
    long: Boolean,
    context: ButtonContext,
    action: ButtonAction?,
    role: ScaleRole = ScaleRole.Cup,
): List<ButtonMapEntry> {
    val rest = filterNot { it.matches(model, button, long, context, role) }
    return if (action == null) rest else rest + ButtonMapEntry(
        model = model,
        role = role,
        button = button.toUByte(),
        long = long,
        context = context,
        action = action,
    )
}

/** "Reset to defaults": every entry for [model] dropped. */
fun List<ButtonMapEntry>.resetModel(model: String, role: ScaleRole = ScaleRole.Cup): List<ButtonMapEntry> =
    filterNot { it.model == model && (it.role ?: ScaleRole.Cup) == role }

/**
 * The map as the core's `set_scale_buttons` JSON: every field written (a
 * missing role / long / context reads as cup / short / any there, but a JSON
 * null would not parse), so the core and the backup agree.
 */
internal fun scaleButtonsJson(entries: List<ButtonMapEntry>): String =
    kotlinx.serialization.json.Json.encodeToString(
        kotlinx.serialization.builtins.ListSerializer(ButtonMapEntry.serializer()),
        entries.map {
            it.copy(role = it.role ?: ScaleRole.Cup, long = it.long ?: false, context = it.context ?: ButtonContext.Any)
        },
    )
