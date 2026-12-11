package coffee.crema.ui.brewlog

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.brew.formatClock
import coffee.crema.brew.methodIcon
import coffee.crema.core.BrewRecipe
import coffee.crema.core.ClockCounts
import coffee.crema.core.DoneCard
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.core.StepGroup
import coffee.crema.core.StepStatus
import coffee.crema.core.StepView
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.RecipeRunUi
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaCard
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.machineBusyForRecipe
import coffee.crema.ui.theme.JetBrainsMono

/*
 * Brew's Manual page on the recipe runner (recipes-unified §3.2, R12; web's
 * `RecipeRunner.svelte`): the core's `RecipeRunView` in the Manual page's
 * frame, for the stage-2 boot. It takes the guided panel's place; the facade
 * boot keeps `ManualBrew`. Every line and number is the core's.
 *
 * - The steps: glyph, label, the core's key number, status; the current one
 *   highlighted.
 * - The current step: prep and body, its clock and progress, the actions the
 *   core allows (with Pause / Resume), and the detach offer on a machine step.
 * - The last cup's Done card until it fades.
 * - The foot: one big button, arm → start → end.
 */

/** The wall clock, ticking while the run moves or a card waits to fade. */
@Composable
internal fun rememberRunNow(run: RecipeRunUi): Long {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    val ticking = run.armedOrLive || run.view?.done != null || run.view?.detachOffer != null
    LaunchedEffect(ticking) {
        now = System.currentTimeMillis()
        while (ticking) {
            kotlinx.coroutines.delay(200)
            now = System.currentTimeMillis()
        }
    }
    return now
}

/** The run's clock, ms, anchored on the wall clock. */
internal fun runElapsedMs(view: RecipeRunView?, now: Long): Long {
    val c = view?.clock ?: return 0
    return (c.elapsedMs + if (c.running) now - c.atMs else 0).coerceAtLeast(0)
}

/** The current step's clock, ms: remaining when it counts down, else elapsed. */
internal fun stepClockMs(view: RecipeRunView?, now: Long): Long? {
    val c = view?.stepClock ?: return null
    val moved = if (c.running) now - c.atMs else 0
    return (if (c.counts == ClockCounts.Down) c.remainingMs - moved else c.remainingMs + moved).coerceAtLeast(0)
}

/** The last cup's card, until it fades. */
internal fun doneCard(view: RecipeRunView?, now: Long): DoneCard? = view?.done?.takeIf { now < it.fadesAtMs }

/** The runner's caption: the phase, or the current step running. */
internal fun runCaption(run: RecipeRunUi): String = when (run.view?.phase) {
    RunPhase.Armed -> run.view.startNote ?: "Pour to start"
    RunPhase.Paused -> "Paused"
    RunPhase.Done, RunPhase.Ended -> "Finished"
    RunPhase.Running -> run.current?.label ?: "Brewing"
    else -> "Ready"
}

private fun statusLabel(s: StepStatus): String? = when (s) {
    StepStatus.Done -> "Done"
    StepStatus.Skipped -> "Skipped"
    StepStatus.Redone -> "Redone"
    StepStatus.Unconfirmed -> "Not confirmed"
    StepStatus.NotRun -> "Not run"
    else -> null
}

/** The current step's actions, as the core allows them. */
internal fun stepActions(run: RecipeRunUi): List<Pair<RunActionKind, String>> {
    val step = run.current ?: return emptyList()
    if (!run.live) return emptyList()
    val a = step.actions
    val hand = step.group == StepGroup.Hand
    return listOfNotNull(
        (RunActionKind.Pause to "Pause").takeIf { hand && run.view?.phase == RunPhase.Running },
        (RunActionKind.Resume to "Resume").takeIf { hand && run.view?.phase == RunPhase.Paused },
        (RunActionKind.Back to "Back").takeIf { a.back },
        (RunActionKind.Redo to "Redo").takeIf { a.redo },
        (RunActionKind.Skip to "Skip").takeIf { hand && a.skip },
        (RunActionKind.MarkDone to "Mark done").takeIf { a.markDone },
        (RunActionKind.Next to "Next").takeIf { hand && a.next },
    )
}

/** The runner's page: the steps beside the current step on a wide screen, stacked on a phone. */
@Composable
internal fun RecipeRunnerBody(vm: MainViewModel, ui: MainUiState, wide: Boolean, modifier: Modifier = Modifier) {
    val run = ui.recipeRun
    val now = rememberRunNow(run)
    if (wide) {
        Row(modifier.testTag("recipe-runner"), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Column(Modifier.width(248.dp).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                RunClockCard(run, now)
                RunStepsCard(run, Modifier.weight(1f).fillMaxWidth(), scroll = true)
            }
            Column(Modifier.weight(1f).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                RunStepCard(vm, run, now, Modifier.fillMaxWidth())
                StoppedLine(run)
            }
        }
    } else {
        Column(
            modifier.testTag("recipe-runner").verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            RunClockCard(run, now)
            RunStepCard(vm, run, now, Modifier.fillMaxWidth())
            StoppedLine(run)
            RunStepsCard(run, Modifier.fillMaxWidth(), scroll = false)
        }
    }
}

@Composable
private fun RunClockCard(run: RecipeRunUi, now: Long) {
    CremaCard(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Eyebrow(run.view?.recipeName ?: "Recipe", color = MaterialTheme.colorScheme.primary)
            Text(
                formatClock(runElapsedMs(run.view, now)),
                style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 40.sp, lineHeight = 44.sp, fontFeatureSettings = "tnum"),
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = if (run.view?.phase == RunPhase.Paused) 0.45f else 1f),
                modifier = Modifier.testTag("recipe-run-clock"),
            )
            Text(runCaption(run), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2)
        }
    }
}

@Composable
private fun RunStepsCard(run: RecipeRunUi, modifier: Modifier, scroll: Boolean) {
    CremaCard(modifier.testTag("recipe-run-steps")) {
        Column(
            Modifier.fillMaxWidth().padding(vertical = 8.dp).then(if (scroll) Modifier.verticalScroll(rememberScrollState()) else Modifier),
        ) {
            run.view?.steps.orEmpty().forEach { s -> RunStepRow(s, current = run.live && s.id == run.view?.current) }
        }
    }
}

@Composable
private fun RunStepRow(s: StepView, current: Boolean) {
    val primary = MaterialTheme.colorScheme.primary
    Row(
        Modifier
            .fillMaxWidth()
            .background(if (current) primary.copy(alpha = 0.14f) else Color.Transparent)
            .then(if (current) Modifier.testTag("recipe-run-step-current") else Modifier)
            .padding(horizontal = 14.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(s.glyph, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.width(20.dp))
        Column(Modifier.weight(1f)) {
            Text(s.label, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold), maxLines = 1, overflow = TextOverflow.Ellipsis)
            s.primary?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        statusLabel(s.status)?.let {
            Text(
                it.uppercase(),
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.5.sp, letterSpacing = 0.6.sp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun RunStepCard(vm: MainViewModel, run: RecipeRunUi, now: Long, modifier: Modifier) {
    val view = run.view
    val current = run.current
    val done = doneCard(view, now)
    CremaCard(modifier.testTag("recipe-run-card")) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp).semantics { liveRegion = LiveRegionMode.Polite },
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            when {
                done != null -> {
                    Eyebrow("Done", color = MaterialTheme.colorScheme.primary)
                    done.lines.forEach { Text(it, style = MaterialTheme.typography.bodyMedium) }
                    listOfNotNull(done.resetLine, done.grindLine).forEach { Note(it) }
                }
                current != null && run.live -> {
                    Eyebrow("Step ${current.number}", color = MaterialTheme.colorScheme.primary)
                    Text(current.label, style = MaterialTheme.typography.titleLarge.copy(fontSize = 20.sp, lineHeight = 24.sp))
                    current.prep?.let { Note(it) }
                    current.primary?.let {
                        Text(it, style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 18.sp, fontFeatureSettings = "tnum"))
                    }
                    current.secondary?.let { Note(it) }
                    current.body?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                    current.refusalNote?.let { Note(it) }
                    stepClockMs(view, now)?.let {
                        Text(
                            formatClock(it),
                            style = TextStyle(fontFamily = JetBrainsMono, fontSize = 28.sp, fontFeatureSettings = "tnum"),
                            modifier = Modifier.testTag("recipe-step-clock"),
                        )
                    }
                    current.progress?.let { ProgressTrack(it.coerceIn(0f, 1f)) }
                    val actions = stepActions(run)
                    if (actions.isNotEmpty()) {
                        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            actions.forEach { (kind, label) ->
                                CremaButton(
                                    onClick = { vm.recipeAct(kind) },
                                    variant = CremaButtonVariant.Text,
                                    enabled = !run.busy,
                                    label = label,
                                    modifier = Modifier.testTag("recipe-act-${kind.string}"),
                                )
                            }
                        }
                    }
                }
                else -> {
                    Eyebrow(view?.recipeName ?: "Recipe", color = MaterialTheme.colorScheme.primary)
                    Note(runCaption(run))
                }
            }
            // "↺ Not part of this recipe" (§3.9): a machine flow the run took,
            // for a moment after it ends.
            val offer = view?.detachOffer
            if (offer != null && now < offer.untilMs && coffee.crema.ui.RecipeRunController.detachTakes(view)) {
                CremaButton(
                    onClick = vm::recipeDetach,
                    variant = CremaButtonVariant.Text,
                    enabled = !run.busy,
                    label = "↺ Not part of this recipe",
                    modifier = Modifier.testTag("recipe-detach"),
                )
            }
        }
    }
}

@Composable
private fun Note(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun StoppedLine(run: RecipeRunUi) {
    if (!run.stopped) return
    Text(
        "The recipe is waiting to be saved. Restart Crema to finish it.",
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.error,
        modifier = Modifier.padding(horizontal = 4.dp).testTag("recipe-run-stopped"),
    )
}

/** What the foot's big button does now. */
internal enum class RunFoot { Arm, Start, StartMachine, End }

/**
 * The big button (web's foot): Start brew arms [recipe]; an armed run's
 * Start now starts it (a machine step's start goes to the machine); a running
 * machine step starts its flow; otherwise End.
 */
internal fun runFoot(run: RecipeRunUi, recipeId: String): RunFoot {
    val view = run.view
    return when {
        view?.runId == null || view.recipeId != recipeId && !run.live -> RunFoot.Arm
        view.phase == RunPhase.Armed -> if (view.steps.firstOrNull()?.group == StepGroup.Machine) RunFoot.StartMachine else RunFoot.Start
        run.live && run.current?.group == StepGroup.Machine && run.current?.status == StepStatus.Current -> RunFoot.StartMachine
        run.live -> RunFoot.End
        else -> RunFoot.Arm
    }
}

/** The foot's controls in place of Coffee, never taller than it (56dp). */
@Composable
internal fun RecipeRunnerControls(vm: MainViewModel, ui: MainUiState, recipe: BrewRecipe, modifier: Modifier = Modifier, fill: Boolean = false) {
    val run = ui.recipeRun
    val enabled = !run.busy && !run.stopped && run.onRecipes
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
        when (runFoot(run, recipe.id)) {
            RunFoot.Arm -> StartBrewButton(
                icon = methodIcon(recipe.method),
                enabled = enabled,
                modifier = if (fill) Modifier.weight(1f) else Modifier,
                onClick = { vm.recipeArm(recipe.id) },
            )
            RunFoot.Start -> PillAction("play", "Start now", tag = "recipe-main") { if (enabled) vm.recipeAct(RunActionKind.Start) }
            RunFoot.StartMachine -> PillAction("play", "Start", tag = "recipe-main") {
                if (enabled && !ui.machineBusyForRecipe()) vm.recipeAct(RunActionKind.StartMachine)
            }
            RunFoot.End -> PillAction("stop", "End", tag = "recipe-main") { if (enabled) vm.recipeAct(RunActionKind.End) }
        }
    }
}
