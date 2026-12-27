package coffee.crema.ui.brewlog

import android.os.SystemClock
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.brew.formatClock
import coffee.crema.brew.methodIcon
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.ClockCounts
import coffee.crema.core.CoffeeButton
import coffee.crema.core.DeviceRole
import coffee.crema.core.HeadlessSource
import coffee.crema.core.MachineState
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunClock
import coffee.crema.core.RunPhase
import coffee.crema.core.RunScaleNote
import coffee.crema.core.RunScaleNoteKind
import coffee.crema.core.StepClock
import coffee.crema.core.StepDetail
import coffee.crema.core.StepDetailSteamInner
import coffee.crema.core.SteamStepView
import coffee.crema.core.ScaleRole
import coffee.crema.core.StartPolicy
import coffee.crema.core.StepKindName
import coffee.crema.core.StepGroup
import coffee.crema.core.StepStatus
import coffee.crema.core.StepView
import coffee.crema.ui.BrewDose
import coffee.crema.ui.brewDose
import coffee.crema.ui.LiveReadouts
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.RecipeRunUi
import coffee.crema.ui.ShotSteps
import coffee.crema.ui.StepCue
import coffee.crema.ui.SteamStepFacts
import coffee.crema.ui.activeStep
import coffee.crema.ui.milkOnDose
import coffee.crema.ui.recipeShot
import coffee.crema.ui.hubLinkDown
import coffee.crema.ui.doseReadingG
import coffee.crema.ui.doseScaleUp
import coffee.crema.ui.hubTakesTaps
import coffee.crema.ui.hubTap
import coffee.crema.ui.recipesOffLine
import coffee.crema.ui.remoteHubLabel
import coffee.crema.ui.remoteStatus
import coffee.crema.ui.rememberModeTargets
import coffee.crema.ui.rememberVessel
import coffee.crema.ui.runStartPolicy
import coffee.crema.ui.startsWithRun
import coffee.crema.ui.steamAtRest
import coffee.crema.core.steamAtTemperature
import coffee.crema.ui.steamDone
import coffee.crema.ui.steamRun
import coffee.crema.ui.steamStepCard
import coffee.crema.ui.stepMilkG
import coffee.crema.ui.stepMilkLine
import coffee.crema.ui.tileVessel
import coffee.crema.ui.waterCountingDown
import coffee.crema.core.WaterFollowKind
import coffee.crema.core.WaterFollowView
import coffee.crema.core.waterCountdownText
import coffee.crema.ui.components.SteamAfter
import coffee.crema.ui.components.SteamRunCard
import coffee.crema.ui.probePlan
import coffee.crema.ui.probeRun
import coffee.crema.ui.components.SteamStepBody
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaCard
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.warningColor
import coffee.crema.ui.convertWeight
import coffee.crema.ui.flowRunning
import coffee.crema.ui.fmt
import coffee.crema.ui.formatWeight
import coffee.crema.ui.press
import coffee.crema.ui.screens.ChannelCard
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import kotlinx.coroutines.delay

/*
 * Brew's Manual page on the recipe runner (recipes-unified §3.2, R12; web's
 * `RecipeRunner.svelte`): the core's `RecipeRunView` in the Manual page's
 * frame. Every line and number is the core's.
 *
 * - The steps: label, the core's key number, status; the current one
 *   highlighted.
 * - The current step: prep and body, its time left (or its target when it
 *   has no time) and progress, the actions the core allows (with Pause /
 *   Resume), and the detach offer on a machine step. Its label and numbers
 *   are its highlighted row, so the card doesn't repeat them.
 * - Before the run moves (no run, or armed): one card, the recipe and its
 *   steps, nothing else (no clock at 0:00, no second card saying the same).
 * - A recipe that weighs on the dose scale (#877): the ready card shows that
 *   scale's live weight and a Tare button (Crema never tares it by itself),
 *   the run's weight tile is that scale's, and the step card has the core's
 *   note when it drops or comes back.
 * - The big clock is the run's elapsed time; the steps list is as tall as its
 *   steps.
 * - A Steam step (#856): the milk to pour, the time set for it, then the steam
 *   itself; the minute after it, the wand and Top up 5 s wait under the next
 *   step or on the Done card. The weight tile is the jug's milk, on the scale
 *   the jug is on.
 * - While its shot runs Brew shows the espresso page instead (#856, X56),
 *   with [RecipeShotSteps]; after it, on a wide screen, that shot's curve
 *   stays under the step card until the run ends.
 * - A finished run's Done card in place of the runner (name, total time,
 *   steps, rating, notes), until the next run moves or it is closed.
 * - The foot: one big button, Start (one tap arms and starts) → End, and
 *   Wake in place of a start that needs the DE1 while it sleeps.
 */

/** The wall clock, ticking while the run moves or a card waits to fade; [stoppedAtMs] when it stands still. */
@Composable
internal fun rememberRunNow(run: RecipeRunUi, stoppedAtMs: Long? = null): Long {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    val ticking = stoppedAtMs == null && (run.armedOrLive || run.view?.done != null || run.view?.detachOffer != null)
    LaunchedEffect(ticking) {
        now = System.currentTimeMillis()
        while (ticking) {
            kotlinx.coroutines.delay(200)
            now = System.currentTimeMillis()
        }
    }
    return stoppedAtMs ?: now
}

/**
 * How far a clock has moved since its anchor. Never negative: a view newer
 * than the ticker's [now] reads as just taken, so the run clock and the step
 * clock move together (web's `runClockAt` / `stepClockAt`).
 */
private fun moved(running: Boolean, atMs: Long, now: Long): Long = if (running) (now - atMs).coerceAtLeast(0) else 0

/** A run clock, ms, at [now]. */
internal fun runClockAt(c: RunClock, now: Long): Long = c.elapsedMs + moved(c.running, c.atMs, now)

/** A step clock, ms, at [now]: remaining when it counts down, else elapsed. */
internal fun stepClockAt(c: StepClock, now: Long): Long {
    val m = moved(c.running, c.atMs, now)
    return if (c.counts == ClockCounts.Down) (c.remainingMs - m).coerceAtLeast(0) else c.remainingMs + m
}

/** The run's clock, ms, anchored on the wall clock. */
internal fun runElapsedMs(view: RecipeRunView?, now: Long): Long = view?.clock?.let { runClockAt(it, now) } ?: 0

/**
 * The step card's figure: the time left on a step that counts down, in whole
 * seconds rounded up ("0:40 left" at its start, "0:00 left" at its end), else
 * the step's target. Never a second elapsed clock: the big clock is the run's.
 */
internal fun stepFigure(clock: StepClock?, target: String?, now: Long): String? {
    if (clock != null && clock.counts == ClockCounts.Down) {
        val ms = stepClockAt(clock, now)
        return "${formatClock((ms + 999) / 1000 * 1000)} left"
    }
    return target
}


/** The runner's caption: the phase, or the current step running. */
internal fun runCaption(run: RecipeRunUi): String = when (run.view?.phase) {
    RunPhase.Armed -> run.view.startNote ?: "Pour to start"
    RunPhase.Paused -> "Paused"
    RunPhase.Done, RunPhase.Ended -> "Finished"
    RunPhase.Running -> run.current?.label ?: "Brewing"
    else -> "Ready"
}

/** The step whose water comes by itself after this shot (#864), or null. */
internal fun followingStep(view: RecipeRunView?): String? =
    view?.waterFollow?.takeIf { it.kind == WaterFollowKind.Follows }?.stepId

private fun statusLabel(s: StepStatus): String? = when (s) {
    StepStatus.Done -> "Done"
    StepStatus.Skipped -> "Skipped"
    StepStatus.Redone -> "Redone"
    StepStatus.Unconfirmed -> "Not confirmed"
    StepStatus.NotRun -> "Not run"
    else -> null
}

/** The actions that wait for a flow on the DE1 to end. */
private val FLOW_WAITS = setOf(RunActionKind.Pause, RunActionKind.Skip)

/** The current step's actions, as the core allows them. */
internal fun stepActions(run: RecipeRunUi): List<Pair<RunActionKind, String>> {
    val step = run.current ?: return emptyList()
    if (!run.live) return emptyList()
    val a = step.actions
    val hand = step.group == StepGroup.Hand
    // Counting down to the water (#864): Skip, or the big Stop.
    if (waterCountingDown(run.view)) return listOfNotNull((RunActionKind.Skip to "Skip").takeIf { a.skip })
    return listOfNotNull(
        (RunActionKind.Pause to "Pause").takeIf { hand && run.view?.phase == RunPhase.Running },
        (RunActionKind.Resume to "Resume").takeIf { hand && run.view?.phase == RunPhase.Paused },
        (RunActionKind.Back to "Back").takeIf { a.back },
        (RunActionKind.Redo to "Redo").takeIf { a.redo },
        (RunActionKind.Skip to "Skip").takeIf { (hand || step.kind == StepKindName.Steam || run.view?.waterFollow?.kind == WaterFollowKind.Waiting) && a.skip },
        (RunActionKind.MarkDone to "Mark done").takeIf { a.markDone },
        (RunActionKind.Next to "Next").takeIf { hand && a.next },
    )
}

/**
 * The steps the ready card lists: the armed run's when it is [recipeId]'s,
 * else the recipe's own as the core draws them ([preview]).
 */
internal fun readySteps(run: RecipeRunUi, recipeId: String, preview: () -> List<StepView>?): List<StepView> {
    val view = run.view
    return if (view?.runId != null && view.recipeId == recipeId && view.phase == RunPhase.Armed) view.steps
    else preview().orEmpty()
}

/**
 * The ready card's line: how an armed run starts, else nothing. On the dose
 * scale only a tap starts it, armed or not, as when a hub armed it (#865).
 */
internal fun readyNote(run: RecipeRunUi, recipeId: String, onDose: Boolean = false): String? {
    if (onDose) return "Tap Start when you pour"
    val view = run.view ?: return null
    if (view.runId == null || view.recipeId != recipeId || view.phase != RunPhase.Armed) return null
    return view.startNote ?: "Pour to start, or tap Start".takeIf { view.armedBy == null }
}

/** The runner's page: the steps beside the current step on a wide screen, stacked on a phone. */
@Composable
internal fun RecipeRunnerBody(
    vm: MainViewModel,
    ui: MainUiState,
    /** The picked recipe. */
    recipe: coffee.crema.ui.DocRecipe,
    wide: Boolean,
    modifier: Modifier = Modifier,
    onNav: (String) -> Unit = {},
    /** The curve of the shot this run has pulled (#856), on a wide screen: in the space under the step card. */
    curve: (@Composable (Modifier) -> Unit)? = null,
) {
    val run = ui.recipeRun
    val now = rememberRunNow(run)
    if (!run.live) {
        Column(
            modifier.testTag("recipe-runner").verticalScroll(rememberScrollState()).then(if (wide) Modifier else Modifier.padding(horizontal = 16.dp)),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            // The run that just finished, in place of the runner: the next
            // cup (armed under it by the core) waits for Start.
            val finished = run.finished
            if (finished != null) RunDoneCard(vm, ui, finished, onNav) else RunReadyCard(vm, ui, recipe)
            RecipesOffLine(ui)
            StoppedLine(run)
        }
        return
    }
    if (wide) {
        Row(modifier.testTag("recipe-runner"), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Column(Modifier.width(248.dp).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                RunClockCard(run, now)
                // As tall as its steps, scrolling only past the page: nothing
                // stretches to the page height.
                RunStepsCard(ui, Modifier.weight(1f, fill = false).fillMaxWidth(), scroll = true)
            }
            Column(Modifier.weight(1f).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                BoxWithConstraints(Modifier.fillMaxWidth()) {
                    if (maxWidth >= TILE_BESIDE_MIN) {
                        Row(horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                            RunWeightTile(vm, ui, Modifier.weight(1f))
                            RunStepCard(vm, ui, now, Modifier.weight(1.6f))
                        }
                    } else {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            RunWeightTile(vm, ui, Modifier.fillMaxWidth())
                            RunStepCard(vm, ui, now, Modifier.fillMaxWidth())
                        }
                    }
                }
                StoppedLine(run)
                curve?.invoke(Modifier.weight(1f).fillMaxWidth())
            }
        }
    } else {
        Column(
            modifier.testTag("recipe-runner").verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            RunClockCard(run, now)
            RunWeightTile(vm, ui, Modifier.fillMaxWidth())
            RunStepCard(vm, ui, now, Modifier.fillMaxWidth())
            StoppedLine(run)
            RunStepsCard(ui, Modifier.fillMaxWidth(), scroll = false)
        }
    }
}

/** [this] with the hub's [run] in place of this remote's own, for the cards that draw a run. */
internal fun MainUiState.showing(run: RecipeRunView): MainUiState = copy(recipeRun = RecipeRunUi(view = run, busy = mirror?.recipeTapping == true))

/**
 * The hub's run on a remote (#859, #860, designs/recipes/runner.html,
 * Remote): the runner's own cards over the hub's view. Their buttons go to
 * the hub, for the run and step shown.
 */
@Composable
internal fun HubRunBody(vm: MainViewModel, ui: MainUiState, run: RecipeRunView, wide: Boolean, modifier: Modifier = Modifier) {
    val shown = ui.showing(run)
    val state = shown.recipeRun
    val now = rememberRunNow(state, stoppedAtMs = ui.mirror?.lostAtMs)
    val page = modifier.testTag("hub-run").verticalScroll(rememberScrollState())
    when {
        run.phase == RunPhase.Armed -> Column(page, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (ui.hubLinkDown()) HubRunBanner(ui)
            else hubDose(ui)?.let { of ->
                CremaCard(Modifier.fillMaxWidth()) {
                    BrewDoseCard(of, Modifier.padding(horizontal = 16.dp)) { g, keepWater -> vm.setBrewDose(of, g, keepWater) }
                }
            }
            RunStepsCard(shown, Modifier.fillMaxWidth(), scroll = false)
        }
        wide -> Row(modifier.testTag("hub-run"), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Column(Modifier.width(248.dp).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                RunClockCard(state, now)
                RunStepsCard(shown, Modifier.weight(1f, fill = false).fillMaxWidth(), scroll = true)
            }
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                HubRunBanner(ui)
                RunWeightTile(vm, shown, Modifier.fillMaxWidth())
                RunStepCard(vm, shown, now, Modifier.fillMaxWidth(), remote = true)
            }
        }
        else -> Column(page, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            HubRunBanner(ui)
            RunClockCard(state, now)
            RunWeightTile(vm, shown, Modifier.fillMaxWidth())
            RunStepCard(vm, shown, now, Modifier.fillMaxWidth(), remote = true)
            RunStepsCard(shown, Modifier.fillMaxWidth(), scroll = false)
        }
    }
}

/** The dose of the hub's hand brew, while this remote may set it (#1215). */
private fun hubDose(ui: MainUiState): BrewDose? = ui.brewDose()?.takeIf { it.view.open && ui.hubTakesTaps() }

/** "Kitchen tablet is making this. Taps here go to it.", or why this remote can't tell any more. */
@Composable
internal fun HubRunBanner(ui: MainUiState) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(MaterialTheme.colorScheme.surfaceContainer)
            .padding(horizontal = 12.dp, vertical = 10.dp).testTag("hub-run-banner"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        PhIcon("devices", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant, contentDescription = null)
        val lost = ui.hubLinkDown()
        Column {
            Text(
                ui.remoteStatus().takeIf { lost }
                    ?: ("${ui.remoteHubLabel()} is making this." + if (ui.hubTakesTaps()) " Taps here go to it." else ""),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurface,
            )
            // Nothing sent from here arrives now.
            if (lost) Text("To stop, use the DE1.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurface)
        }
    }
}

/** The flow the hub's run waits for at the machine, by the group head's name for it; null for a hand step or a paused run. */
internal fun hubRunWaitsFor(run: RecipeRunView): String? =
    when (run.activeStep()?.takeIf { it.group == StepGroup.Machine && run.phase != RunPhase.Paused }?.kind) {
        StepKindName.Shot -> "Espresso"
        StepKindName.Steam -> "Steam"
        StepKindName.Water -> "Hot water"
        else -> null
    }

/**
 * In Coffee's place under the hub's run, what to do next: the button to press
 * at the machine, or the runner's own big button, which goes to the hub
 * (#860). A view-only remote reads where to go on instead.
 */
@Composable
internal fun HubRunFoot(vm: MainViewModel, ui: MainUiState, run: RecipeRunView, modifier: Modifier = Modifier) {
    // The banner says what to do while the link is down.
    if (ui.hubLinkDown()) return
    // Already running: the mode's own Stop is what there is to do.
    if (ui.machineStateName in setOf(MachineState.Espresso, MachineState.Steam, MachineState.HotWater)) return
    // The hub's water is about to start by itself (#864): Brew's Stop, which the hub always takes.
    if (waterCountingDown(run)) {
        return Row(modifier, horizontalArrangement = Arrangement.Center) {
            StartBrewButton(
                icon = "stop", enabled = true, modifier = Modifier, label = RunFoot.Stop.name, tag = "hub-run-stop",
                container = StopContainer, content = StopContent, onClick = vm::stopShot,
            )
        }
    }
    val flow = hubRunWaitsFor(run)
    val hub = ui.remoteHubLabel()
    val atMachine = flow != null && ui.runStartPolicy() == StartPolicy.GroupHeadOnly
    // From here an armed recipe only begins; its first flow is the next tap.
    val foot = runFoot(ui.showing(run).recipeRun, run.recipeId).let { if (run.phase == RunPhase.Armed) RunFoot.Start else it }
    // The hub takes a machine start only for a DE1 known to start from the
    // app, and only while the run is going: paused, it says Resume first.
    val offered = !foot.startsStep ||
        ui.runStartPolicy() == StartPolicy.AppStart && run.phase == RunPhase.Running
    if (ui.hubTakesTaps() && foot != RunFoot.Arm && offered) {
        return HubRunButton(vm, ui, run, if (ui.de1Asleep && foot.startsStep) RunFoot.Wake else foot, modifier)
    }
    Row(
        modifier.clip(RoundedCornerShape(999.dp)).background(MaterialTheme.colorScheme.surfaceContainer)
            .padding(horizontal = 18.dp, vertical = 9.dp).testTag("hub-run-foot"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        val icon = when (flow) { "Espresso" -> "coffee"; "Steam" -> "cloud"; null -> "devices"; else -> "drop" }
        PhIcon(icon, sizeDp = 22, tint = MaterialTheme.colorScheme.primary, contentDescription = null)
        Column {
            Text(
                buildAnnotatedString {
                    if (flow == null) append("Go on at $hub")
                    else {
                        append(if (atMachine) "Press " else "Start ")
                        withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(flow) }
                        append(if (atMachine) " on the group head" else " on $hub")
                    }
                },
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
            )
            if (atMachine) Text("At the machine · $hub’s DE1", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** The runner's big button for the hub's [run], on its run and step: the next step's is another button. */
@Composable
private fun HubRunButton(vm: MainViewModel, ui: MainUiState, run: RecipeRunView, foot: RunFoot, modifier: Modifier) {
    val waiting = ui.showing(run).recipeRun.busy
    Row(modifier, horizontalArrangement = Arrangement.Center) {
        key(foot, run.press) {
            if (foot == RunFoot.End) PillAction("stop", "End", tag = "hub-run-main") { if (!waiting) vm.hubRecipeAct(RunActionKind.End, run.press) }
            else if (foot == RunFoot.Wake) WakeButton(vm, Modifier, tag = "hub-run-wake")
            else StartBrewButton(
                icon = if (foot == RunFoot.StartSteam) "cloud" else "play",
                enabled = !waiting,
                modifier = Modifier,
                label = if (foot == RunFoot.StartSteam) "Start steam" else "Start",
                tag = "hub-run-main",
                onClick = { vm.hubRecipeAct(if (foot == RunFoot.Start) RunActionKind.Start else RunActionKind.StartMachine, run.press) },
            )
        }
    }
}

/** The run weighs on the dose scale (#877). */
private val RecipeRunView?.onDose: Boolean get() = this?.weighsOn == DeviceRole.DoseScale

/** From this width the weight tile sits beside the step card. */
private val TILE_BESIDE_MIN = 560.dp

/** The weight and flow on the scale the run weighs on, against the step's target (web's WEIGHT tile). */
@Composable
private fun RunWeightTile(vm: MainViewModel, ui: MainUiState, modifier: Modifier) {
    val steam = ui.recipeRun.steamStep
    val step = ui.steamMilk.view?.step?.takeIf { it.stepId == ui.recipeRun.view?.current }
    val target = ui.recipeRun.current?.target?.g ?: steam?.let { stepMilkG(step, it) }
    LiveReadouts(vm.live) { live ->
        val cup = if (steam == null) null else rememberVessel(ui, live, ScaleRole.Cup)
        val onDose = if (steam == null) ui.recipeRun.view.onDose else ui.milkOnDose(live, cup)
        // On a Steam step, the milk in the jug.
        val jug = if (steam == null) null else if (onDose) rememberVessel(ui, live, ScaleRole.Dose) else ui.tileVessel(cup)
        // A dropped or quiet scale's last reading isn't the weight now, nor is its flow.
        val g = if (onDose) ui.doseReadingG(live).takeIf { ui.doseScaleUp } else live.scaleWeightG.takeIf { ui.scaleState == ScaleBleManager.State.READY }
        val flow = (if (onDose) live.doseScaleFlowGPerS else live.scaleFlowGPerS).takeIf { g != null }
        val weight = convertWeight(g?.coerceAtLeast(0f), ui.weightUnit)
        ChannelCard(
            modifier.testTag(if (onDose) "recipe-run-dose" else "recipe-run-weight"),
            primLabel = if (onDose) "Dose scale" else "Weight", primIcon = "scales", primColor = CremaTheme.telemetry.weight,
            primValue = jug?.number ?: weight.value, primUnit = jug?.unit ?: weight.unit,
            secLabel = "Flow", secColor = CremaTheme.telemetry.weight2,
            secValue = flow?.let { fmt("%.1f", it) } ?: "—", secUnit = "g/s",
            target = jug?.takeIf { it.muted }?.line ?: target?.let { "target ${formatWeight(it, ui.weightUnit)}" },
            dimmed = jug?.muted == true,
        )
    }
}

/** The ready card's dose scale: its live weight and Tare, or that it isn't connected. */
@Composable
private fun ReadyDoseScale(vm: MainViewModel, ui: MainUiState) {
    val connected = ui.doseScale.connected
    Row(
        Modifier.fillMaxWidth().padding(top = 4.dp).testTag("recipe-ready-dose"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(Modifier.size(8.dp).background(if (connected) CremaTheme.telemetry.success else warningColor(), CircleShape))
        if (connected) {
            Text("Dose scale", style = MaterialTheme.typography.bodyMedium)
            LiveReadouts(vm.live) { live ->
                Text(
                    formatWeight(live.doseScaleWeightG?.coerceAtLeast(0f), ui.weightUnit),
                    style = TextStyle(fontFamily = JetBrainsMono, fontSize = 16.sp, fontFeatureSettings = "tnum"),
                    color = CremaTheme.telemetry.weight,
                    modifier = Modifier.testTag("recipe-ready-dose-weight"),
                )
            }
            Spacer(Modifier.weight(1f))
            CremaButton(onClick = vm::tareDoseScale, variant = CremaButtonVariant.Outlined, label = "Tare", modifier = Modifier.testTag("recipe-ready-dose-tare"))
        } else {
            Text(
                "The dose scale isn\u2019t connected. Connect it, or start now and tap Next yourself.",
                style = MaterialTheme.typography.bodyMedium,
                color = warningColor(),
            )
        }
    }
}

/** The core's note on the run's scale: lost, back, or back with another zero (#877). */
@Composable
private fun ScaleNote(note: RunScaleNote) {
    val back = note.kind == RunScaleNoteKind.Back
    Row(Modifier.testTag("recipe-scale-note"), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        PhIcon(
            if (back) "check" else "warning",
            sizeDp = 18,
            tint = if (back) CremaTheme.telemetry.success else warningColor(),
            contentDescription = null,
        )
        Text(
            buildAnnotatedString {
                withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(note.title) }
                note.body?.let { append(" $it") }
            },
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

/** Why the hot water after the shot didn't start by itself (#864). */
@Composable
private fun WaterWaits(water: WaterFollowView) {
    Row(Modifier.testTag("recipe-water-waits"), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        PhIcon("warning", sizeDp = 18, tint = warningColor(), contentDescription = null)
        Text(
            buildAnnotatedString {
                water.title?.let { withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(it) } }
                water.body?.let { append(" $it") }
            },
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

/** "Water in 4 s", and what is about to run into the cup (#864). */
@Composable
private fun WaterCountdown(water: WaterFollowView, now: Long) {
    Text(
        waterCountdownText(water.endsAtMs, now),
        style = TextStyle(fontFamily = JetBrainsMono, fontSize = 28.sp, fontFeatureSettings = "tnum"),
        modifier = Modifier.testTag("recipe-water-countdown"),
    )
    water.body?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
}

/** A finished run: its name, total time, steps, rating and what's next. */
@Composable
private fun RunDoneCard(vm: MainViewModel, ui: MainUiState, f: coffee.crema.ui.FinishedRun, onNav: (String) -> Unit) {
    val row = remember(f.card.runId, ui.history.version) { vm.recipeRunRow(f.card.runId) }
    val total = f.totalMs ?: row?.durationMs?.takeIf { it > 0 }
    CremaCard(Modifier.fillMaxWidth().testTag("recipe-run-done")) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp).semantics { liveRegion = LiveRegionMode.Polite },
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Eyebrow("Done", color = MaterialTheme.colorScheme.primary)
                androidx.compose.foundation.layout.Spacer(Modifier.weight(1f))
                coffee.crema.ui.components.PhIcon(
                    "x",
                    sizeDp = 18,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    contentDescription = "Close",
                    modifier = Modifier
                        .clickable(role = androidx.compose.ui.semantics.Role.Button) { vm.dismissRecipeDone() }
                        .testTag("recipe-done-close"),
                )
            }
            Text(f.recipeName ?: "Recipe", style = MaterialTheme.typography.titleLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
            total?.let {
                Text(
                    formatClock(it),
                    style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 40.sp, lineHeight = 44.sp, fontFeatureSettings = "tnum"),
                    modifier = Modifier.testTag("recipe-done-total"),
                )
            }
            f.card.lines.forEach { Text(it, style = MaterialTheme.typography.bodyMedium) }
            RunSteamAfter(vm, ui)
            listOfNotNull(f.card.resetLine, f.card.grindLine).forEach { Note(it) }
            if (row != null) {
                coffee.crema.ui.components.CremaStarRating(
                    value = row.rating ?: 0,
                    onChange = { r -> vm.updateShot(row.id, r, row.notes.orEmpty()) },
                    modifier = Modifier.padding(top = 4.dp).testTag("recipe-done-rating"),
                )
                CremaButton(
                    onClick = { vm.openShotInHistory(row.id); onNav("history") },
                    variant = CremaButtonVariant.Text,
                    icon = "pencil-simple",
                    label = "Notes in History",
                    modifier = Modifier.testTag("recipe-done-history"),
                )
            }
        }
    }
}

/** [recipe] as it would start now. The cup's dose is the core's, and so is
 *  what becomes of its water (#864): read again as either changes. */
@Composable
private fun rememberReadyView(vm: MainViewModel, ui: MainUiState, recipe: coffee.crema.ui.DocRecipe): RecipeRunView? =
    remember(recipe.id, ui.brewLibrary, ui.resolvedCup, ui.recipeRun.dose, ui.weightUnit, ui.tempUnit, ui.waterFollow.rev) { vm.recipeReadyView(recipe.id) }

/** Before the run moves: the recipe and its steps, in one card. */
@Composable
private fun RunReadyCard(vm: MainViewModel, ui: MainUiState, recipe: coffee.crema.ui.DocRecipe) {
    val run = ui.recipeRun
    val ready = rememberReadyView(vm, ui, recipe)
    val onDose = remember(recipe.id, ui.brewLibrary) { vm.recipeWeighsOn(recipe.id) } == DeviceRole.DoseScale
    val steps = readySteps(run, recipe.id) { ready?.steps }
    val dose = run.dose?.takeIf { it.recipeId == recipe.id && it.view.open }
    CremaCard(Modifier.fillMaxWidth().testTag("recipe-run-ready")) {
        Column(Modifier.fillMaxWidth().padding(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Eyebrow(recipe.methodName ?: "Recipe", color = MaterialTheme.colorScheme.primary)
                Text(recipe.name.ifBlank { "Untitled recipe" }, style = MaterialTheme.typography.titleLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
                readyNote(run, recipe.id, onDose)?.let { Note(it) }
                armedOver(run, recipe.id)?.let { ArmedOver(it, onUndo = vm::undoHubRecipe.takeIf { run.headlessUndo == run.view?.runId }) }
                if (onDose) ReadyDoseScale(vm, ui)
                dose?.let { of -> BrewDoseCard(of) { g, keepWater -> vm.setBrewDose(of, g, keepWater) } }
            }
            if (steps.isNotEmpty()) {
                Column(Modifier.fillMaxWidth().padding(top = 6.dp)) {
                    // A shot's profile, a temperature: what Start will use (web's rows).
                    steps.forEach { s -> RunStepRow(s, current = false, milk = s.secondary) }
                }
            }
            ready?.waterFollow?.body?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp).testTag("recipe-water-ready"),
                )
            }
        }
    }
}

/** "Armed over MQTT" on the ready card of [recipeId], when nobody at the app armed it (#865); null otherwise. */
internal fun armedOver(run: RecipeRunUi, recipeId: String): String? {
    val view = run.view?.takeIf { it.runId != null && it.recipeId == recipeId && it.phase == RunPhase.Armed } ?: return null
    return when (view.armedBy) {
        HeadlessSource.Mqtt -> "Armed over MQTT"
        HeadlessSource.HomeAssistant -> "Armed by Home Assistant"
        HeadlessSource.Widget -> "Armed from the widget"
        null -> null
    }
}

/** Where the arm came from, with its Undo while this session has one. */
@Composable
private fun ArmedOver(text: String, onUndo: (() -> Unit)?) {
    Row(
        Modifier.fillMaxWidth().padding(top = 6.dp).testTag("recipe-armed-over"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        PhIcon("house", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant, contentDescription = null)
        Note(text)
        if (onUndo != null) {
            CremaButton(onClick = onUndo, variant = CremaButtonVariant.Text, label = "Undo", modifier = Modifier.testTag("recipe-armed-undo"))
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
private fun RunStepsCard(ui: MainUiState, modifier: Modifier, scroll: Boolean) {
    val run = ui.recipeRun
    CremaCard(modifier.testTag("recipe-run-steps")) {
        Column(
            Modifier.fillMaxWidth().padding(vertical = 8.dp).then(if (scroll) Modifier.verticalScroll(rememberScrollState()) else Modifier),
        ) {
            run.view?.steps.orEmpty().forEach { s -> RunStepRow(s, current = run.live && s.id == run.view?.current, milk = ui.stepMilk(s), follows = s.id == followingStep(run.view)) }
            run.view?.brewDose?.lockedLine?.let { BrewDoseLocked(it) }
        }
    }
}

/** The steps Brew shows beside [recipe]'s shot, or null when it shows another page. */
@Composable
internal fun rememberRecipeShot(vm: MainViewModel, ui: MainUiState, recipe: coffee.crema.ui.DocRecipe?): ShotSteps? =
    recipe?.let { ui.recipeShot { remember(it.id, ui.brewLibrary) { vm.recipePreviewSteps(it.id) } } }

/**
 * Whether Brew shows the "This cup" chip: its changes are an espresso shot's,
 * so not with a recipe that has no Shot step, picked here ([manual], [recipe])
 * or run by the [hub], unless its hand brew's dose is typed (#1215).
 */
@Composable
internal fun cupChipShown(vm: MainViewModel, ui: MainUiState, view: coffee.crema.core.CupView?, manual: Boolean, recipe: coffee.crema.ui.DocRecipe?, hub: RecipeRunView?): Boolean {
    if (!manual && hub == null || view?.brewItem != null) return true
    val steps = hub?.steps
        ?: ui.recipeRun.view?.takeIf { ui.recipeRun.armedOrLive }?.steps
        ?: recipe?.let { remember(it.id, ui.brewLibrary) { vm.recipePreviewSteps(it.id) } }
    return steps.orEmpty().any { it.kind == StepKindName.Shot }
}

/**
 * The recipe's steps beside its shot (#856, X56), in the Phase card's place on
 * the espresso page; the list follows the current step. On a phone each step
 * is one line and two show, so the whole chart fits under them.
 */
@Composable
internal fun RecipeShotSteps(ui: MainUiState, shot: ShotSteps, phone: Boolean, modifier: Modifier = Modifier) {
    val at = shot.steps.indexOfFirst { it.id == shot.current }
    val list = rememberLazyListState(at.coerceAtLeast(0))
    LaunchedEffect(at) { if (at >= 0) list.animateScrollToItem(at) }
    val line = with(LocalDensity.current) { 20.sp.toDp() } + 9.dp
    CremaCard(modifier.fillMaxWidth().testTag("recipe-shot-steps")) {
        LazyColumn(
            Modifier.fillMaxWidth().padding(vertical = if (phone) 4.dp else 8.dp).then(if (phone) Modifier.heightIn(max = line * 2) else Modifier),
            state = list,
        ) {
            itemsIndexed(shot.steps, key = { _, s -> s.id }) { i, s ->
                ShotStepLine(s, current = i == at, if (phone) Modifier.height(line) else Modifier.padding(vertical = 7.dp), second = !phone, milk = ui.stepMilk(s), follows = s.id == shot.follows)
            }
        }
    }
}

/** A step beside its shot: its number, label and key number, then "Now" or
 *  its outcome; with [second], a line for its profile or milk too. */
@Composable
private fun ShotStepLine(s: StepView, current: Boolean, inner: Modifier, second: Boolean, milk: String?, follows: Boolean) {
    val primary = MaterialTheme.colorScheme.primary
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        Modifier
            .fillMaxWidth()
            .background(if (current) primary.copy(alpha = 0.14f) else Color.Transparent)
            .then(if (current) Modifier.testTag("recipe-run-step-current") else Modifier)
            .then(inner)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text("${s.number}", style = MaterialTheme.typography.bodySmall, color = if (current) primary else muted)
        Column(Modifier.weight(1f)) {
            Text(
                buildAnnotatedString {
                    withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(s.label) }
                    s.primary?.let { withStyle(SpanStyle(color = muted)) { append("  $it") } }
                },
                style = MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp, lineHeight = 18.sp),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (second) (milk ?: s.secondary)?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        (if (current) "Now" else statusLabel(s.status) ?: "Follows".takeIf { follows })?.let { StepTag(it, if (current) primary else muted) }
    }
}

@Composable
private fun StepTag(text: String, color: Color) =
    Text(text.uppercase(), style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.5.sp, letterSpacing = 0.6.sp), color = color)

@Composable
private fun RunStepRow(s: StepView, current: Boolean, milk: String? = null, follows: Boolean = false) {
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
        Column(Modifier.weight(1f)) {
            Text(s.label, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold), maxLines = 1, overflow = TextOverflow.Ellipsis)
            s.primary?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            milk?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        (statusLabel(s.status) ?: "Follows".takeIf { follows })?.let { StepTag(it, MaterialTheme.colorScheme.onSurfaceVariant) }
    }
}

/** How long the step card flashes after a cue, as v0.13.0's guided brew. */
internal const val CUE_FLASH_MS = 900L

/** Whether [cue] shows now: from the cue, for [CUE_FLASH_MS]. Not on a page opened later. */
@Composable
private fun cueFlashes(cue: StepCue?): Boolean {
    fun left() = cue?.let { it.atMs + CUE_FLASH_MS - SystemClock.elapsedRealtime() } ?: 0L
    var on by remember(cue) { mutableStateOf(left() > 0) }
    LaunchedEffect(cue) {
        delay(left().coerceAtLeast(0L))
        on = false
    }
    return on
}

@Composable
private fun RunStepCard(vm: MainViewModel, ui: MainUiState, now: Long, modifier: Modifier, /** The hub's run on a remote (#859): its buttons go to the hub. */ remote: Boolean = false) {
    val run = ui.recipeRun
    val view = run.view
    val current = run.current
    val steam = run.steamStep
    val steaming = steam != null && ui.steamRun() != null
    val milk = ui.steamMilk.view?.step?.takeIf { steam != null && it.stepId == current?.id }
    // The visual cue: always on, a change of colour with no movement, so it suits "Remove animations" too.
    val flash = cueFlashes(run.stepCue)
    val copper = MaterialTheme.colorScheme.primary
    CremaCard(modifier.testTag("recipe-run-card"), border = BorderStroke(1.dp, copper).takeIf { flash }) {
        Column(
            Modifier.fillMaxWidth()
                .then(if (flash) Modifier.testTag("recipe-step-flash").background(copper.copy(alpha = 0.10f)) else Modifier)
                .padding(horizontal = 16.dp, vertical = 12.dp).semantics { liveRegion = LiveRegionMode.Polite },
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            when {
                current != null && run.live -> {
                    // The step's label and numbers are its highlighted row;
                    // the card adds its text, time left, progress and actions.
                    current.prep?.let { Note(it) }
                    current.body?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                    current.refusalNote?.let { Note(it) }
                    val note = view?.scaleNote
                    note?.let { ScaleNote(it) }
                    val water = view?.waterFollow
                    if (water?.kind == WaterFollowKind.Waiting) WaterWaits(water)
                    // While the scale's weight says nothing, neither does the
                    // step's target: only a time left is shown.
                    val blind = note != null && note.kind != RunScaleNoteKind.Back
                    val timed = view?.stepClock?.counts == ClockCounts.Down
                    if (water != null && waterCountingDown(view)) WaterCountdown(water, now)
                    else if (steaming) RunSteaming(vm, ui)
                    else if (steam != null && milk != null) RunSteamStep(vm, ui, steam, milk)
                    else if (!blind || timed) stepFigure(view?.stepClock, current.primary, now)?.let {
                        Text(
                            it,
                            style = TextStyle(fontFamily = JetBrainsMono, fontSize = 28.sp, fontFeatureSettings = "tnum"),
                            modifier = Modifier.testTag("recipe-step-clock"),
                        )
                    }
                    if ((!blind || timed) && !waterCountingDown(view)) current.progress?.let { ProgressTrack(it.coerceIn(0f, 1f)) }
                    // A steam on its step has its own buttons.
                    val actions = when {
                        steaming || remote && !ui.hubTakesTaps() -> emptyList()
                        // A remote's Redo is for a lost step on screen: the done step before is the hub's own.
                        remote -> stepActions(run).filter { (kind) ->
                            view?.press?.let { hubTap(kind, it, 0) } != null &&
                                (kind != RunActionKind.Redo || current.status == StepStatus.Unconfirmed)
                        }
                        else -> stepActions(run)
                    }
                    if (actions.isNotEmpty()) {
                        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            // The next step's button is another one, as the foot's.
                            actions.forEach { (kind, label) -> key(kind, view?.press) {
                                CremaButton(
                                    onClick = { if (remote) view?.press?.let { vm.hubRecipeAct(kind, it) } else vm.recipeAct(kind, pressed = view?.press) },
                                    variant = CremaButtonVariant.Text,
                                    // The core takes neither while the machine runs (web's runner).
                                    enabled = !run.busy && !(kind in FLOW_WAITS && ui.flowRunning()),
                                    label = label,
                                    modifier = Modifier.testTag("recipe-act-${kind.string}"),
                                )
                            } }
                        }
                    }
                }
                else -> {
                    Eyebrow(view?.recipeName ?: "Recipe", color = MaterialTheme.colorScheme.primary)
                    Note(runCaption(run))
                }
            }
            // A machine step first: the hand brew's dose can still change.
            (if (remote) hubDose(ui) else run.dose?.takeIf { run.live && it.recipeId == view?.recipeId && it.view.open })?.let { of ->
                BrewDoseCard(of) { g, keepWater -> vm.setBrewDose(of, g, keepWater) }
            }
            RunSteamAfter(vm, ui, remote)
            // "↺ Not part of this recipe" (§3.9): a machine flow the run took,
            // for a moment after it ends.
            val offer = view?.detachOffer
            if (!remote && offer != null && now < offer.untilMs && coffee.crema.ui.RecipeRunController.detachTakes(view)) {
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

/** The live run's current step, when it is a Steam step. */
private val RecipeRunUi.steamStep: StepDetailSteamInner? get() = (current?.detail as? StepDetail.Steam)?.content?.takeIf { live }

private fun MainUiState.jugName(id: String?): String? = containers.firstOrNull { it.id == id }?.name

/** "Oat · Small jug" for a Steam step: the core leaves its milk and jug to the shell's words. */
private fun MainUiState.stepMilk(s: StepView): String? = (s.detail as? StepDetail.Steam)?.content?.let { stepMilkLine(it, jugName(it.vesselId)) }

/** The Steam step that is current, before it steams (#856). */
@Composable
private fun RunSteamStep(vm: MainViewModel, ui: MainUiState, detail: StepDetailSteamInner, step: SteamStepView) {
    val targetC = rememberModeTargets(ui).steamTempC
    LiveReadouts(vm.live) { live ->
        val card = steamStepCard(
            step, detail,
            SteamStepFacts(
                jug = ui.jugName(step.containerId ?: detail.vesselId),
                scale = ui.scaleState == ScaleBleManager.State.READY || ui.doseScaleUp,
                fromMilk = ui.steamFromMilk,
                heater = live.steamTemp?.takeIf { !steamAtTemperature(it, targetC) }?.let { it to targetC },
                flowMlS = ui.steamMilk.view?.flowMlS,
                unit = ui.weightUnit,
                tempUnit = ui.tempUnit,
            ),
        )
        SteamStepBody(
            card, poured = (ui.steamMilk.view?.milkG ?: 0f) / (stepMilkG(step, detail) ?: 1f), groupHead = ui.runStartPolicy() == StartPolicy.GroupHeadOnly,
            onCalibrate = vm.steamMilk::openCalibration.takeIf { ui.mirror == null }, probe = ui.probePlan(),
        )
    }
}

/** The steam running now, as Brew's card has it. */
@Composable
private fun RunSteaming(vm: MainViewModel, ui: MainUiState) {
    val steam = ui.steamRun() ?: return
    LiveReadouts(vm.live) { live ->
        SteamRunCard(steam, live.modeElapsedMs, wide = true, ui.weightUnit, vm.steamMilk::stopSooner.takeIf { ui.mirror == null }, vm::stopShot, bare = true, probe = ui.probeRun())
    }
}

/**
 * A steam off its step (a top up, the group head), then the minute after one.
 * Its buttons start steam, which would end hot water or a shot, so they show
 * only while the DE1 is at rest.
 */
@Composable
private fun RunSteamAfter(vm: MainViewModel, ui: MainUiState, remote: Boolean = false) {
    val running = ui.steamRun() != null && ui.recipeRun.steamStep == null
    // Its buttons act on the run, so a remote has none.
    val done = ui.steamDone()?.takeIf { !remote && ui.steamAtRest() }
    if (!running && done == null) return
    HorizontalDivider(Modifier.padding(vertical = 6.dp), color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.1f))
    if (running) RunSteaming(vm, ui)
    else if (done != null) SteamAfter(done, onTopUp = vm.steamMilk::topUp, onStart = vm::tapRecipeTopUpSteam)
}

@Composable
private fun Note(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

/** Why Start is off, beside it: the history can't hold a run (#860). */
@Composable
private fun RecipesOffLine(ui: MainUiState) {
    Text(
        ui.recipesOffLine() ?: return,
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.padding(horizontal = 4.dp).testTag("recipes-off"),
    )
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
internal enum class RunFoot { Arm, Start, StartMachine, StartSteam, Wake, Stop, Purge, End }

/**
 * The big button (web's foot), one label, Start, until the run moves: Arm
 * arms [recipe] and starts it in the same tap; an armed run's Start starts
 * it (a Shot or Hot water step's start goes to the machine); a running
 * machine step starts its flow, a Steam step with its own Start steam (#856);
 * otherwise End. All of it only with no flow to stop
 * ([brewStop]), whatever the run or its step: this foot is in Brew's place.
 */
internal fun runFoot(run: RecipeRunUi, recipeId: String): RunFoot {
    val view = run.view
    return when {
        view?.runId == null || view.recipeId != recipeId && !run.live -> RunFoot.Arm
        view.phase == RunPhase.Armed -> if (view.activeStep()?.startsWithRun == true) RunFoot.StartMachine else RunFoot.Start
        run.live && run.current?.group == StepGroup.Machine && run.current?.status == StepStatus.Current ->
            if (run.current?.kind == StepKindName.Steam) RunFoot.StartSteam else RunFoot.StartMachine
        run.live -> RunFoot.End
        else -> RunFoot.Arm
    }
}

/**
 * Brew's Stop now, or null: while a shot runs or is starting, or hot water, a
 * flush or steam runs, or the water after a shot is about to (#864). The steam card's rules hold: Purge while the wand
 * puffs, and none for steam only the group head stops.
 */
internal fun MainUiState.brewStop(): RunFoot? = if (shotStarting || waterCountingDown(recipeRun.view)) RunFoot.Stop else when (machineStateName) {
    MachineState.Espresso, MachineState.HotWater, MachineState.HotWaterRinse -> RunFoot.Stop
    MachineState.Steam -> steamMilk.view?.running.let { if (it?.appStop == false) null else if (it?.puffing == true) RunFoot.Purge else RunFoot.Stop }
    else -> null
}

/** The DE1 is connected and asleep: a start that needs it is Wake, as on Brew's Coffee button (#1299). */
private val MainUiState.de1Asleep: Boolean
    get() = bleState == De1BleManager.State.READY && machineStateName == MachineState.Sleep

/** A running recipe's step waits for its start on the DE1. */
private val RunFoot.startsStep: Boolean get() = this == RunFoot.StartMachine || this == RunFoot.StartSteam

/**
 * The foot now: Brew's Stop, else [runFoot]. Under a steam only the group head
 * stops, nothing starts one. While the DE1 sleeps, Wake in place of a start
 * that needs it: any start of a recipe that [needsDe1], or a running recipe's
 * machine step.
 */
internal fun MainUiState.recipeFoot(recipeId: String, needsDe1: Boolean): RunFoot = brewStop() ?: runFoot(recipeRun, recipeId).let {
    when {
        it == RunFoot.StartSteam && machineStateName == MachineState.Steam -> RunFoot.End
        de1Asleep && (if (recipeRun.live) it.startsStep else needsDe1) -> RunFoot.Wake
        else -> it
    }
}

/** [brewStop] can be tapped: as on Brew, a shot's needs the DE1 ready, and the other flows' don't. */
internal fun MainUiState.brewStopEnabled(): Boolean =
    bleState == De1BleManager.State.READY || !shotStarting && machineStateName != MachineState.Espresso

/** Coffee's Wake (#1299) in a recipe's foot: the same tap, which does nothing once the DE1 is awake. */
@Composable
private fun WakeButton(vm: MainViewModel, modifier: Modifier, tag: String) =
    StartBrewButton(icon = "sun", enabled = true, modifier = modifier, label = "Wake", tag = tag, onClick = { vm.coffeeTap(CoffeeButton.Wake) })

/** The foot's controls in place of Coffee, never taller than it (56dp). */
@Composable
internal fun RecipeRunnerControls(vm: MainViewModel, ui: MainUiState, recipe: coffee.crema.ui.DocRecipe, modifier: Modifier = Modifier, fill: Boolean = false) {
    val run = ui.recipeRun
    val enabled = !run.busy && !run.stopped && run.booted && ui.recipesOffLine() == null
    // One tap makes the shot and its hot water (#864).
    val withWater = !run.live && rememberReadyView(vm, ui, recipe)?.waterFollow?.kind == WaterFollowKind.Ready
    val needsDe1 = remember(recipe.id, ui.brewLibrary) { vm.recipeNeedsDe1(recipe.id) }
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
        // Each label is its own button: a press never lands on one it didn't begin on.
        when (val foot = ui.recipeFoot(recipe.id, needsDe1)) {
            // Brew's Stop, whatever the runner is busy with.
            RunFoot.Stop, RunFoot.Purge -> key(foot) {
                StartBrewButton(
                    icon = "stop",
                    enabled = ui.brewStopEnabled(),
                    modifier = if (fill) Modifier.weight(1f) else Modifier,
                    label = foot.name,
                    tag = "recipe-stop",
                    container = StopContainer,
                    content = StopContent,
                    onClick = { vm.tapRecipeStop(foot) },
                )
            }
            RunFoot.End -> key(foot, run.view?.press) {
                PillAction("stop", "End", tag = "recipe-main") { if (enabled) vm.recipeAct(RunActionKind.End, pressed = run.view?.press) }
            }
            // Only wakes the DE1: the recipe waits, whatever the runner is busy with.
            RunFoot.Wake -> key(foot) { WakeButton(vm, if (fill) Modifier.weight(1f) else Modifier, tag = "recipe-wake") }
            // Its run and step too: the next cup's Start, or the next step's, is another button.
            else -> key(foot, run.view?.press) { StartBrewButton(
                icon = if (foot == RunFoot.StartSteam) "cloud" else methodIcon(recipe.method),
                enabled = enabled,
                modifier = if (fill) Modifier.weight(1f) else Modifier,
                label = when {
                    foot == RunFoot.StartSteam -> "Start steam"
                    withWater && (foot == RunFoot.Arm || foot == RunFoot.StartMachine) -> "Start shot + water"
                    else -> "Start"
                },
                tag = "recipe-main",
                onClick = {
                    val pressed = run.view?.press
                    when (foot) {
                        RunFoot.Arm -> vm.recipeStart(recipe.id)
                        RunFoot.Start -> vm.recipeAct(RunActionKind.Start, pressed = pressed)
                        // A flow on the DE1: the core refuses it, a message.
                        else -> vm.recipeAct(RunActionKind.StartMachine, pressed = pressed)
                    }
                },
            ) }
        }
    }
}
