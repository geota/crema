package coffee.crema.ui.brewlog

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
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
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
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
import coffee.crema.core.ClockCounts
import coffee.crema.core.CoffeeButton
import coffee.crema.core.DeviceRole
import coffee.crema.core.HeadlessSource
import coffee.crema.core.MachineSession
import coffee.crema.core.MachineState
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunClock
import coffee.crema.core.RunPhase
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.ScaleRole
import coffee.crema.ui.milkOnDose
import coffee.crema.ui.doseReadingG
import coffee.crema.ui.doseScaleUp
import coffee.crema.ui.rememberVessel
import coffee.crema.ui.stepMilkG
import coffee.crema.ui.tileVessel
import coffee.crema.ui.wakeLabel
import coffee.crema.ui.convertWeight
import coffee.crema.ui.fmt
import coffee.crema.ui.screens.ChannelCard
import coffee.crema.core.RunLead
import coffee.crema.core.RunScaleNote
import coffee.crema.core.RunScaleNoteKind
import coffee.crema.core.StepClock
import coffee.crema.core.StepDetail
import coffee.crema.core.StepDetailSteamInner
import coffee.crema.core.StartPolicy
import coffee.crema.core.StepKindName
import coffee.crema.core.StepGroup
import coffee.crema.core.StepStatus
import coffee.crema.core.StepView
import coffee.crema.ui.BrewDose
import coffee.crema.ui.brewDose
import coffee.crema.ui.brewGrindView
import coffee.crema.ui.components.CupLines
import coffee.crema.ui.cupShot
import coffee.crema.ui.hubRunShown
import coffee.crema.ui.openShot
import coffee.crema.ui.LiveReadouts
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.RecipeRunUi
import coffee.crema.ui.ShotSteps
import coffee.crema.ui.activeStep
import coffee.crema.ui.recipeShot
import coffee.crema.ui.hubLinkDown
import coffee.crema.ui.hubTakesTaps
import coffee.crema.ui.hubTap
import coffee.crema.ui.recipesOffLine
import coffee.crema.ui.remoteHubLabel
import coffee.crema.ui.remoteStatus
import coffee.crema.ui.runStartPolicy
import coffee.crema.ui.runLive
import coffee.crema.ui.startsWithRun
import coffee.crema.ui.steamAtRest
import coffee.crema.ui.steamDone
import coffee.crema.ui.steamRun
import coffee.crema.ui.stepMilkLine
import coffee.crema.ui.waterCountingDown
import coffee.crema.core.WaterFollowKind
import coffee.crema.core.WaterFollowView
import coffee.crema.core.waterCountdownText
import coffee.crema.ui.components.SteamAfter
import coffee.crema.ui.brewDefaults
import coffee.crema.ui.recipeCurve
import coffee.crema.ui.finishedOf
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaCard
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.warningColor
import coffee.crema.ui.flowRunning
import coffee.crema.ui.formatWeight
import coffee.crema.ui.press
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import kotlinx.coroutines.delay

/*
 * Brew's page for a recipe (recipe-brew-page.md; web's `RecipeRunner.svelte`):
 * the core's `RecipeRunView` in the profile page's cards. Every number is the core's.
 *
 * - Before Start: the ready card for the recipe's own shot, or its water or
 *   milk ([RecipeReady]), then the steps and the machine. Hand steps only:
 *   the steps lead.
 * - While it runs one card leads ([LeadCardBox]): what to do now, one big
 *   number against its target, and what makes it move on. Under it the small
 *   actions the core allows, the steps, the shot this run has pulled and the
 *   machine.
 * - While its shot runs Brew shows the espresso page instead (#856, X56),
 *   with [RecipeShotSteps].
 * - Done keeps the same frame (name, total time, what was made, rating,
 *   notes), until the next run moves or it is closed.
 * - The foot: one big button. Next on a hand step, Start for what the DE1
 *   makes, Stop while it runs, Wake in place of a start that needs the DE1
 *   while it sleeps. Each is mapped by name, and a press only does what the
 *   button showed as it began ([PressGuard]).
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

/** The step whose water comes by itself after this shot (#864), or null. */
internal fun followingStep(view: RecipeRunView?): String? =
    view?.waterFollow?.takeIf { it.kind == WaterFollowKind.Follows }?.stepId

/** The actions that wait for a flow on the DE1 to end. */
private val FLOW_WAITS = setOf(RunActionKind.Pause, RunActionKind.Skip)

/** The small actions under the lead card, as the core allows them. Next, Resume and a lost step's first way on are the big button ([runFoot]). */
internal fun stepActions(run: RecipeRunUi): List<Pair<RunActionKind, String>> {
    val step = run.current ?: return emptyList()
    if (!run.live) return emptyList()
    val a = step.actions
    val hand = step.group == StepGroup.Hand
    // Counting down to the water (#864): Skip, or the big Stop.
    if (waterCountingDown(run.view)) return listOfNotNull((RunActionKind.Skip to "Skip").takeIf { a.skip })
    return listOfNotNull(
        (RunActionKind.Pause to "Pause").takeIf { hand && run.view?.phase == RunPhase.Running },
        (RunActionKind.Back to "Back").takeIf { a.back },
        (RunActionKind.Redo to "Redo").takeIf { a.redo },
        (RunActionKind.Skip to "Skip").takeIf { (hand || step.kind == StepKindName.Steam || run.view?.waterFollow?.kind == WaterFollowKind.Waiting) && a.skip },
        (RunActionKind.MarkDone to "Mark done").takeIf { a.markDone },
        RunActionKind.End to "End",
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

/**
 * The runner's page: the steps beside what leads on a wide screen, stacked on
 * a phone. Before Start a wide screen shows a recipe's shot on Brew's own
 * page ([recipeReadyOnBrew]), not here.
 */
@Composable
internal fun RecipeRunnerBody(
    vm: MainViewModel,
    ui: MainUiState,
    /** The picked recipe. */
    recipe: coffee.crema.ui.DocRecipe,
    wide: Boolean,
    modifier: Modifier = Modifier,
    onNav: (String) -> Unit = {},
    onSettings: (String) -> Unit = {},
    /** Brew's readings on a wide screen: they only show here. */
    channels: @Composable () -> Unit = {},
) {
    val run = ui.recipeRun
    val now = rememberRunNow(run)
    val gap = Arrangement.spacedBy(if (wide) 8.dp else 10.dp)
    val shot = ui.recipeCurve()
    val needsDe1 = remember(recipe.id, ui.brewLibrary) { vm.recipeNeedsDe1(recipe.id) }
    // Only the phone's tiles say it, and only for a recipe the DE1 has a part in.
    val brewTemp = if (wide || !needsDe1) null else (rememberRecipeShotPreview(vm, ui, recipe)?.cup ?: run.shotCup)?.brewTemp?.value
    val onDose = run.view.onDose
    val machine: @Composable () -> Unit = {
        if (wide) {
            // The channel cards have the brew scale.
            if (run.live) RunWeightTile(vm, ui, Modifier.fillMaxWidth(), doseOnly = needsDe1)
            if (needsDe1) channels()
        } else LiveReadouts(vm.live) {
            // A run's own scale: the jug's on a Steam step.
            val scale = when {
                !run.live -> null
                if (run.steamStep == null) onDose else ui.milkOnDose(it, rememberVessel(ui, it, ScaleRole.Cup)) -> ScaleRole.Dose
                else -> ScaleRole.Cup
            }
            if (needsDe1 || ui.scaleState == ScaleBleManager.State.READY || ui.doseScaleUp) coffee.crema.ui.phone.MachineTiles(ui, it, ui.bleState == De1BleManager.State.READY, machine = needsDe1, recipeScale = scale, brewTemp = brewTemp) }
    }
    if (!run.live) {
        val lead: @Composable () -> Unit = {
            RunningFlowCard(vm, ui)
            // The run that just finished, in place of the runner: the next
            // cup (armed under it by the core) waits for Start.
            val finished = run.finishedOf(recipe.id)
            if (finished != null) {
                RunDoneCard(vm, ui, finished, onNav)
                if (shot && !wide) ThisShotCard(vm, ui, emptyList())
            } else RecipeReady(vm, ui, recipe, onNav, onSettings)
            RecipeStatusLines(ui)
        }
        if (wide && needsDe1) WidePage(modifier.testTag("recipe-runner"), lead) {
            machine()
            if (shot) ThisShotCard(vm, ui, emptyList(), Modifier.weight(1f), fill = true)
        } else Column(modifier.testTag("recipe-runner").verticalScroll(rememberScrollState()).widthIn(max = 640.dp), verticalArrangement = gap) {
            lead()
            machine()
        }
        return
    }
    val lead: @Composable () -> Unit = {
        RunLeadCard(vm, ui, now, Modifier.fillMaxWidth())
        RunActions(vm, ui, now)
        StoppedLine(run)
    }
    if (wide) WidePage(modifier.testTag("recipe-runner"), lead, steps = { RunStepsCard(vm, ui, it, scroll = true) }) {
        machine()
        if (shot) ThisShotCard(vm, ui, run.view?.steps.orEmpty(), Modifier.weight(1f), fill = true)
    } else Column(modifier.testTag("recipe-runner").verticalScroll(rememberScrollState()), verticalArrangement = gap) {
        lead()
        RunStepsCard(vm, ui, Modifier.fillMaxWidth(), scroll = false)
        if (shot) ThisShotCard(vm, ui, run.view?.steps.orEmpty())
        machine()
    }
}

/**
 * The tablet's page of a recipe (step-types.html): what leads and its steps on
 * the left, the readings over the shot's curve on the right. The curve takes
 * the height the readings leave, so it always ends above the foot; with no
 * curve that space stays empty.
 */
@Composable
private fun WidePage(modifier: Modifier, lead: @Composable () -> Unit, steps: (@Composable (Modifier) -> Unit)? = null, right: @Composable ColumnScope.() -> Unit) {
    val gap = Arrangement.spacedBy(8.dp)
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        BoxWithConstraints(Modifier.width(380.dp).fillMaxHeight()) {
            // On a short screen each part scrolls, and the steps keep some room.
            val most = if (steps == null) maxHeight else maxHeight - 96.dp
            Column(verticalArrangement = gap) {
                Column(Modifier.heightIn(max = most).verticalScroll(rememberScrollState()), verticalArrangement = gap) { lead() }
                // As tall as its steps, scrolling only past the page.
                steps?.invoke(Modifier.weight(1f, fill = false).fillMaxWidth())
            }
        }
        Column(Modifier.weight(1f).fillMaxHeight(), verticalArrangement = gap, content = right)
    }
}

/** Steam or hot water that runs with no recipe under way, a top up say: how it is doing. The foot has its buttons. */
@Composable
internal fun RunningFlowCard(vm: MainViewModel, ui: MainUiState) {
    if (ui.machineStateName != MachineState.Steam && ui.machineStateName != MachineState.HotWater) return
    LiveReadouts(vm.live) { live ->
        flowLead(ui, live)?.let { LeadCardBox(it, flash = false, total = null, dimmed = false, onCalibrate = null, modifier = Modifier.fillMaxWidth()) }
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
                    BrewDoseCard(of, Modifier.padding(horizontal = 16.dp), vm::recipeEditorOpened) { g, keepWater -> vm.setBrewDose(of, g, keepWater) }
                }
            }
            ui.openShot(run.recipeId)?.let { of -> CremaCard(Modifier.fillMaxWidth()) { ShotDoseLine(ui, of, Modifier.padding(horizontal = 16.dp)) } }
            RunStepsCard(vm, shown, Modifier.fillMaxWidth(), scroll = false)
        }
        wide -> WidePage(
            modifier.testTag("hub-run"),
            lead = {
                HubRunBanner(ui)
                RunLeadCard(vm, shown, now, Modifier.fillMaxWidth(), remote = true)
                RunActions(vm, shown, now, remote = true)
            },
            steps = { RunStepsCard(vm, shown, it, scroll = true) },
        ) { RunWeightTile(vm, shown, Modifier.fillMaxWidth()) }
        else -> Column(page, verticalArrangement = Arrangement.spacedBy(10.dp)) {
            HubRunBanner(ui)
            RunLeadCard(vm, shown, now, Modifier.fillMaxWidth(), remote = true)
            RunActions(vm, shown, now, remote = true)
            RunStepsCard(vm, shown, Modifier.fillMaxWidth(), scroll = false)
            RunWeightTile(vm, shown, Modifier.fillMaxWidth())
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
internal fun HubRunFoot(vm: MainViewModel, ui: MainUiState, run: RecipeRunView, modifier: Modifier = Modifier, /** Its Stop takes the whole width, as the recipe's own. */ fill: Boolean = false) {
    // The banner says what to do while the link is down.
    if (ui.hubLinkDown()) return
    // Brew's Stop, or Purge: one button from the countdown (#864) through the
    // start to the end of the pour. A view-only remote's says why it can't.
    val stop = ui.hubStop(run)
    if (stop != null) {
        val control = stop.control(null)
        vm.pressGuard.Shows(BIG_BUTTON, control.id)
        return Row(modifier, horizontalArrangement = Arrangement.Center) {
            key(stop) {
                StartBrewButton(
                    icon = "stop", enabled = true, modifier = (if (fill) Modifier.weight(1f) else Modifier).pressOf(vm.pressGuard, BIG_BUTTON, control), label = stop.name, tag = "hub-run-stop",
                    container = StopContainer, content = StopContent, onClick = vm::stopShot,
                )
            }
        }
    }
    // Something else of the hub's runs, or steam only its group head stops.
    if (ui.machineStateName in setOf(MachineState.Espresso, MachineState.Steam, MachineState.HotWater)) return
    val flow = hubRunWaitsFor(run)
    val hub = ui.remoteHubLabel()
    val atMachine = flow != null && ui.runStartPolicy() == StartPolicy.GroupHeadOnly
    // From here an armed recipe only begins; its first flow is the next tap.
    val foot = runFoot(ui.showing(run).recipeRun, run.recipeId).let { if (run.phase == RunPhase.Armed) RunFoot.Start else it }
    // The hub takes a machine start only for a DE1 known to start from the
    // app, and only while the run is going: paused, it says Resume first.
    val offered = when (foot) {
        RunFoot.StartMachine, RunFoot.StartSteam -> ui.runStartPolicy() == StartPolicy.AppStart && run.phase == RunPhase.Running
        RunFoot.Start, RunFoot.Next, RunFoot.MarkDone, RunFoot.Redo, RunFoot.Skip -> true
        // The hub's own, or nothing to press.
        RunFoot.Resume, RunFoot.Arm, RunFoot.Wake, RunFoot.Stop, RunFoot.Purge, RunFoot.None -> false
    }
    if (ui.hubTakesTaps() && offered) {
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

/**
 * What stops the hub's flow in its [run] now ([brewStop]), or null: water it
 * counts down to, has asked for or pours, and steam the app can stop. Water
 * that waits for a press at the group head hasn't begun.
 */
private fun MainUiState.hubStop(run: RecipeRunView): RunFoot? = when {
    !runLive(run) -> null
    waterCountingDown(run) -> RunFoot.Stop
    machineStateName == MachineState.HotWater || machineStateName == MachineState.Steam -> brewStop()
    run.starting == MachineSession.Water && runStartPolicy() != StartPolicy.GroupHeadOnly -> RunFoot.Stop
    else -> null
}

/** The runner's big button for the hub's [run], on its run and step: the next step's is another button. */
@Composable
private fun HubRunButton(vm: MainViewModel, ui: MainUiState, run: RecipeRunView, foot: RunFoot, modifier: Modifier) {
    val waiting = ui.showing(run).recipeRun.busy
    // What each button asks the hub, by name; null is not a remote's to ask.
    val asks = when (foot) {
        RunFoot.Start -> RunActionKind.Start
        RunFoot.StartMachine, RunFoot.StartSteam -> RunActionKind.StartMachine
        RunFoot.Next -> RunActionKind.Next
        RunFoot.MarkDone, RunFoot.Redo, RunFoot.Skip -> foot.recovers?.first
        RunFoot.Arm, RunFoot.Resume, RunFoot.Wake, RunFoot.Stop, RunFoot.Purge, RunFoot.None -> null
    }
    val control = foot.control(run.press)
    val focus = LocalFocusManager.current
    vm.pressGuard.Shows(BIG_BUTTON, control.id)
    Row(modifier, horizontalArrangement = Arrangement.Center) {
        key(foot, run.press) {
            val pressed = Modifier.pressOf(vm.pressGuard, BIG_BUTTON, control)
            if (foot == RunFoot.Wake) WakeButton(vm, ui, pressed, tag = "hub-run-wake")
            else if (asks != null) StartBrewButton(
                icon = if (foot.recovers != null) null else when (foot) { RunFoot.StartSteam -> "cloud"; RunFoot.Next -> "arrow-right"; else -> "play" },
                enabled = !waiting,
                modifier = pressed,
                label = foot.recovers?.second ?: when (foot) { RunFoot.StartSteam -> "Start steam"; RunFoot.Next -> "Next"; else -> "Start" },
                tag = "hub-run-main",
                onClick = {
                    if (vm.pressGuard.takes(BIG_BUTTON, control)) {
                        focus.clearFocus() // A dose still being typed goes first.
                        vm.hubRecipeAct(asks, run.press)
                    }
                },
            )
        }
    }
}

/** The run weighs on the dose scale (#877). */
private val RecipeRunView?.onDose: Boolean get() = this?.weighsOn == DeviceRole.DoseScale

/** The weight and flow on the scale the run weighs on, against the step's target (web's WEIGHT tile). Not while the lead card has that weight itself, nor with no scale. */
@Composable
private fun RunWeightTile(vm: MainViewModel, ui: MainUiState, modifier: Modifier, doseOnly: Boolean = false) {
    val view = ui.recipeRun.view
    if (view?.lead == RunLead.Weight || ui.scaleState != ScaleBleManager.State.READY && !ui.doseScaleUp) return
    val steam = ui.recipeRun.steamStep
    val step = ui.steamMilk.view?.step?.takeIf { it.stepId == ui.recipeRun.view?.current }
    val target = ui.recipeRun.current?.target?.g ?: steam?.let { stepMilkG(step, it) }
    LiveReadouts(vm.live) { live ->
        val cup = if (steam == null) null else rememberVessel(ui, live, ScaleRole.Cup)
        val onDose = if (steam == null) ui.recipeRun.view.onDose else ui.milkOnDose(live, cup)
        if (doseOnly && !onDose) return@LiveReadouts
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
    Row(Modifier.testTag("recipe-scale-note").semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite }, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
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
    Row(Modifier.testTag("recipe-water-waits").semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite }, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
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
            Text(f.recipeName ?: "Recipe", style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.Medium), maxLines = 2, overflow = TextOverflow.Ellipsis)
            total?.let {
                Figure(LeadFigure(formatClock(it)), tag = "recipe-done-total")
            }
            f.card.lines.forEach { Text(it, style = MaterialTheme.typography.bodyMedium) }
            RunSteamAfter(vm, ui)
            // A recipe with one shot ends its cup in the core's lines, with Save (#1494).
            if (ui.cupShot()?.let { f.recipeId == null || it.recipeId == f.recipeId } == true) CupLines(rememberDoneCup(vm, ui, f), ui, vm, Modifier.testTag("recipe-done-cup"))
            else listOfNotNull(f.card.resetLine, f.card.grindLine).forEach { Note(it) }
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

/** What the cup that is Done leaves for the next one, read again as either or the recipe changes. */
@Composable
private fun rememberDoneCup(vm: MainViewModel, ui: MainUiState, f: coffee.crema.ui.FinishedRun): coffee.crema.core.CupView? =
    remember(f.card.runId, ui.resolvedCup, ui.recipeRun.save, ui.recipeRun.view, ui.brewLibrary, ui.brewGrindView(), ui.tempUnit, ui.weightUnit, ui.lastShot) { vm.cupView() }

/** [recipe] as it would start now. The cup's dose is the core's, and so is
 *  what becomes of its water (#864): read again as either changes. */
@Composable
private fun rememberReadyView(vm: MainViewModel, ui: MainUiState, recipe: coffee.crema.ui.DocRecipe): RecipeRunView? =
    remember(recipe.id, ui.brewLibrary, ui.resolvedCup, ui.recipeRun.dose, ui.cupShot(), ui.recipeRun.steam, ui.weightUnit, ui.tempUnit, ui.waterFollow.rev) { vm.recipeReadyView(recipe.id) }

/** What the next shot of [recipe] would start with (its own profile, this cup), read again as either or the run's step changes, not with each weigh; null for no curve. */
@Composable
internal fun rememberRecipeShotPreview(vm: MainViewModel, ui: MainUiState, recipe: coffee.crema.ui.DocRecipe): coffee.crema.ui.RecipeShot? =
    remember(recipe.id, ui.brewLibrary, ui.profiles, ui.resolvedCup, ui.brewDefaults(), ui.recipeRun.pickRev, ui.recipeRun.view?.let { v -> listOf(v.press, v.phase, v.starting, v.steps.map { it.status }) }, ui.recipeRun.dose, ui.cupShot()) { vm.recipeShotPreview(recipe.id) }

/** The picked recipe's shot, while a wide screen shows it on Brew's own page: before Start, with no card of a finished run up. */
@Composable
internal fun recipeReadyOnBrew(vm: MainViewModel, ui: MainUiState, recipe: coffee.crema.ui.DocRecipe?): coffee.crema.ui.RecipeShot? =
    if (recipe == null || ui.recipeRun.live || ui.recipeRun.finishedOf(recipe.id) != null) null else rememberRecipeShotPreview(vm, ui, recipe)

/**
 * Before the run moves: the profile page's ready card for the recipe's own
 * shot, or for its water or milk when it pulls none, then the steps. A recipe
 * of hand steps only has nothing to be ready: its steps lead.
 */
@Composable
private fun RecipeReady(vm: MainViewModel, ui: MainUiState, recipe: coffee.crema.ui.DocRecipe, onNav: (String) -> Unit, onSettings: (String) -> Unit) {
    val ready = rememberReadyView(vm, ui, recipe)
    val steps = readySteps(ui.recipeRun, recipe.id) { ready?.steps }
    val shot = rememberRecipeShotPreview(vm, ui, recipe)
    val first = steps.firstOrNull { it.kind == StepKindName.Shot } ?: steps.firstOrNull { it.group == StepGroup.Machine }
    if (first != null) coffee.crema.ui.phone.ReadyHero(ui, vm.live, ui.bleState == De1BleManager.State.READY, wakeWith = "Wake", onRequestReady = vm::requestReadyNotification, onConnectThrough = vm::switchToSecondary) {
        if (shot != null) coffee.crema.ui.phone.ReadyShot(
            ui, shot.profile,
            dose = shot.cup.dose.value.toDouble(), yieldOut = shot.cup.yieldG.value.toDouble(),
            brewTemp = shot.cup.brewTemp.value, preinfS = shot.cup.preinf.value.toDouble(),
            line = ui.openShot(recipe.id)?.let { of -> { ShotDoseLine(ui, of, style = SHOT_LINE_LARGE) } },
        ) else {
            // The dose stands also while the shot's profile isn't known yet.
            val open = ui.openShot(recipe.id)
            if (open != null) ShotDoseLine(ui, open, style = SHOT_LINE_LARGE)
            else readyAmount(first, ui.weightUnit, ui.tempUnit)?.let { Figure(it, tag = "recipe-ready-amount") }
        }
    }
    RecipeReadySteps(vm, ui, recipe, named = first == null, onSettings = onSettings)
    // The shot before this one, under the steps: as on the profile's page.
    ui.lastShot?.takeIf { first?.kind == StepKindName.Shot }?.let { last ->
        coffee.crema.ui.phone.LastShotCard(
            ui, last, vm::loadShot, vm::historyRow,
            onOpenLastShot = { id -> vm.openShotInHistory(id); onNav("history") },
            onRate = { id, r -> vm.updateShot(id, r, vm.historyRow(id)?.notes ?: "") },
        )
    }
}

/** The ready card's number with no shot to preview: "250 g water at 95 °C", "200 g milk", "28 s steam". */
internal fun readyAmount(step: StepView, unit: String, tempUnit: String): LeadFigure? {
    val amount = step.amount(unit) ?: return null
    // "× 3 the shot" is no number of its own.
    val plain = Regex("[0-9.]+ \\S+").matches(amount)
    val temp = (step.detail as? StepDetail.Water)?.content?.tempC?.let { coffee.crema.ui.formatTempCompact(it, tempUnit) }
    val what = when (step.kind) {
        StepKindName.Water -> "water" + temp?.let { " at $it" }.orEmpty()
        StepKindName.Steam -> if ((step.detail as? StepDetail.Steam)?.content?.milkG != null) "milk" else "steam"
        else -> null
    }
    return if (plain) LeadFigure(amount.substringBefore(' '), amount.substringAfter(' '), what) else LeadFigure(amount, of = what)
}

/** The recipe's steps before Start, with what stands beside them: who armed it, the dose, and the water after the shot. */
@Composable
internal fun RecipeReadySteps(
    vm: MainViewModel,
    ui: MainUiState,
    recipe: coffee.crema.ui.DocRecipe,
    /** Nothing above says which recipe this is. */
    named: Boolean = false,
    /** Its shot, with no card above that has it: the line over the steps (X91). */
    shot: coffee.crema.ui.CupShot? = null,
    modifier: Modifier = Modifier,
    onSettings: (String) -> Unit,
) {
    val run = ui.recipeRun
    val ready = rememberReadyView(vm, ui, recipe)
    val steps = readySteps(run, recipe.id) { ready?.steps }
    val onDose = remember(recipe.id, ui.brewLibrary) { vm.recipeWeighsOn(recipe.id) } == DeviceRole.DoseScale
    val dose = run.dose?.takeIf { it.recipeId == recipe.id && it.view.open }
    val rows = rememberCupRows(vm, ui, recipe.id)
    CremaCard(modifier.fillMaxWidth().testTag("recipe-run-ready")) {
        Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                if (named) {
                    Eyebrow(recipe.methodName ?: "Recipe", color = MaterialTheme.colorScheme.primary)
                    Text(recipe.name.ifBlank { "Untitled recipe" }, style = MaterialTheme.typography.titleLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
                } else Eyebrow("Steps", Modifier.padding(bottom = 2.dp))
                readyNote(run, recipe.id, onDose)?.let { Note(it) }
                armedOver(run, recipe.id)?.let { ArmedOver(it, onUndo = vm::undoHubRecipe.takeIf { run.headlessUndo == run.view?.runId }) }
                if (onDose) ReadyDoseScale(vm, ui)
                dose?.let { of -> BrewDoseCard(of, onOpen = vm::recipeEditorOpened) { g, keepWater -> vm.setBrewDose(of, g, keepWater) } }
            }
            shot?.let { ShotDoseLine(ui, it, Modifier.padding(horizontal = 16.dp)) }
            steps.forEach { s -> StepRow(s, ui.stepRow(s, current = null, follows = null), Modifier.padding(vertical = 7.dp), edit = rows.edit(s)) }
            ui.cupShot()?.takeIf { it.recipeId == recipe.id }?.view?.lockedLine?.let { BrewDoseLocked(it, "shot-locked") }
            ready?.waterFollow?.body?.let { Note(it, Modifier.padding(horizontal = 16.dp, vertical = 6.dp).testTag("recipe-water-ready")) }
            if (steps.waterAfterShot() && ui.waterFollow.setting?.shown == true) Row(
                Modifier.padding(horizontal = 16.dp).testTag("recipe-water-setting"),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Note("Hot water after the shot: ${if (ui.waterAfterShot) "On" else "Off"}", Modifier.weight(1f, fill = false))
                CremaButton(onClick = { onSettings("brew") }, variant = CremaButtonVariant.Text, label = "Change", modifier = Modifier.testTag("recipe-water-change"))
            }
        }
    }
}

/** Hot water comes right after the shot: what the setting is about. */
internal fun List<StepView>.waterAfterShot(): Boolean = zipWithNext().any { (a, b) -> a.kind == StepKindName.Shot && b.kind == StepKindName.Water }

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
private fun RunStepsCard(vm: MainViewModel, ui: MainUiState, modifier: Modifier, scroll: Boolean) {
    val run = ui.recipeRun
    val rows = rememberCupRows(vm, ui, run.view?.recipeId)
    CremaCard(modifier.testTag("recipe-run-steps")) {
        Column(
            Modifier.fillMaxWidth().padding(vertical = 8.dp).then(if (scroll) Modifier.verticalScroll(rememberScrollState()) else Modifier),
        ) {
            run.view?.steps.orEmpty().forEach { s ->
                StepRow(s, ui.stepRow(s, current = run.view?.current.takeIf { run.live }, follows = followingStep(run.view)), Modifier.padding(vertical = 7.dp), edit = rows.edit(s))
            }
            run.view?.brewDose?.lockedLine?.let { BrewDoseLocked(it) }
            run.view?.shot?.lockedLine?.let { BrewDoseLocked(it, "shot-locked") }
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
 * Whether a phone's page of [recipe], or of the [hub]'s run, has a hand brew's
 * dose stepper now: the "This cup" chip is in its heading then, where it moves
 * nothing, and over the page without one.
 */
internal fun doseStepperOn(ui: MainUiState, recipe: coffee.crema.ui.DocRecipe?, hub: RecipeRunView?): Boolean {
    if (hub != null) return hubDose(ui) != null
    val run = ui.recipeRun
    val at = when {
        run.live -> run.view?.recipeId
        recipe == null || run.finishedOf(recipe.id) != null -> null
        else -> recipe.id
    } ?: return false
    return run.dose?.let { it.recipeId == at && it.view.open } == true
}

/**
 * The recipe's steps beside its shot (#856, X56), in the Phase card's place on
 * the espresso page; the list follows the current step. On a phone each step
 * is one line and two show, so the whole chart fits under them.
 */
@Composable
internal fun RecipeShotSteps(vm: MainViewModel, ui: MainUiState, shot: ShotSteps, phone: Boolean, modifier: Modifier = Modifier) {
    val at = shot.steps.indexOfFirst { it.id == shot.current }
    val list = rememberLazyListState(at.coerceAtLeast(0))
    LaunchedEffect(at) { if (at >= 0) list.animateScrollToItem(at) }
    val line = with(LocalDensity.current) { 20.sp.toDp() } + 9.dp
    val run = ui.hubRunShown() ?: ui.recipeRun.view?.takeIf { ui.recipeRun.armedOrLive }
    // A phone's lines are too low to tap: its milk is in Quick Controls meanwhile.
    val rows = if (phone) null else rememberCupRows(vm, ui, run?.recipeId)
    CremaCard(modifier.fillMaxWidth().testTag("recipe-shot-steps")) {
        LazyColumn(
            Modifier.fillMaxWidth().padding(vertical = if (phone) 4.dp else 8.dp).then(if (phone) Modifier.heightIn(max = line * 2) else Modifier),
            state = list,
        ) {
            itemsIndexed(shot.steps, key = { _, s -> s.id }) { i, s ->
                // The shot is on its way or running: its step is now, not next.
                val row = ui.stepRow(s, shot.current, shot.follows).let { if (i == at) it.copy(tag = "Now") else it }
                StepRow(s, row, if (phone) Modifier.height(line) else Modifier.padding(vertical = 7.dp), compact = phone, edit = rows?.edit(s))
            }
        }
        // On a phone the chart needs its room: the row, and the chip over it, have the numbers.
        if (!phone) run?.shot?.lockedLine?.let { BrewDoseLocked(it, "shot-locked") }
    }
}

/** The run's one card on top ([LeadCardBox]), with the step's own words and the notes that go with it. */
@Composable
private fun RunLeadCard(vm: MainViewModel, ui: MainUiState, now: Long, modifier: Modifier, /** The hub's run on a remote (#859). */ remote: Boolean = false) {
    val run = ui.recipeRun
    val view = run.view
    val step = run.current
    // The visual cue: always on, a change of colour with no movement, so it suits "Remove animations" too.
    val flash = cueFlashes(run.stepCue)
    val counting = waterCountingDown(view) && ui.machineStateName != MachineState.HotWater
    // A flow from the group head leads over a hand step, whose words would read as being about it.
    val own = step != null && (step.group == StepGroup.Machine || !ui.flowRunning())
    LiveReadouts(vm.live) { live ->
        val card = if (counting) LeadCard(eyebrow = "Hot water") else rememberLead(ui, live, now, canTap = !remote || ui.hubTakesTaps(), hub = ui.remoteHubLabel().takeIf { remote })
        LeadCardBox(
            card, flash,
            total = formatClock(runElapsedMs(view, now)),
            dimmed = view?.phase == RunPhase.Paused,
            onCalibrate = vm.steamMilk::openCalibration.takeIf { ui.mirror == null },
            modifier = modifier,
            words = { lead ->
                val polite = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
                if (own) {
                    step?.prep?.let { Note(it, polite) }
                    // Not twice, when it is the title.
                    step?.body?.takeIf { it != lead?.title }?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                }
                step?.refusalNote?.let { Note(it, polite) }
            },
        ) {
            view?.scaleNote?.let { ScaleNote(it) }
            val water = view?.waterFollow
            if (water?.kind == WaterFollowKind.Waiting) WaterWaits(water)
            if (water != null && counting) WaterCountdown(water, now)
            // Hand steps first: the shot can still change.
            ui.openShot(view?.recipeId)?.let { of -> ShotDoseLine(ui, of) }
            // A machine step first: the hand brew's dose can still change.
            (if (remote) hubDose(ui) else run.dose?.takeIf { run.live && it.recipeId == view?.recipeId && it.view.open })?.let { of ->
                BrewDoseCard(of, onOpen = vm::recipeEditorOpened) { g, keepWater -> vm.setBrewDose(of, g, keepWater) }
            }
            // Its buttons act on the run, so a remote has none.
            if (!remote) RunSteamAfter(vm, ui)
        }
    }
}

/** The small actions under the lead card, each only while the core allows it. They wrap. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun RunActions(vm: MainViewModel, ui: MainUiState, now: Long, remote: Boolean = false) {
    val run = ui.recipeRun
    val view = run.view ?: return
    val allowed = when {
        remote && !ui.hubTakesTaps() -> emptyList()
        // Only the group head ends this steam: the recipe can still be left.
        ui.machineStateName == MachineState.Steam && ui.brewStop() == null -> stepActions(run).filter { (kind) -> kind == RunActionKind.End }
        // The big Stop is what there is to do; the count to the water can be skipped too.
        ui.brewStop() != null && !waterCountingDown(view) -> emptyList()
        // A remote's Redo is for a lost step on screen: the done step before is the hub's own.
        remote -> stepActions(run).filter { (kind) ->
            hubTap(kind, view.press, 0) != null && (kind != RunActionKind.Redo || run.current?.status == StepStatus.Unconfirmed)
        }
        else -> stepActions(run)
    }
    // The shot the run took, for a moment after it ends (§3.9).
    val offer = view.detachOffer?.takeIf { o ->
        !remote && now < o.untilMs && coffee.crema.ui.RecipeRunController.detachTakes(view) && view.steps.any { it.id == o.stepId && it.kind == StepKindName.Shot }
    }
    // The big button's own isn't repeated.
    val big = runFoot(run, view.recipeId).recovers?.first
    val actions = allowed.filter { (kind) -> kind != big }
    val row = actions.map { (kind) -> kind } + listOfNotNull(offer?.let { RunActionKind.Detach })
    SideEffect { vm.pressGuard.row(row) }
    if (row.isEmpty()) return
    FlowRow(Modifier.fillMaxWidth().testTag("recipe-actions"), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        // The next step's button is another one, as the foot's.
        actions.forEach { (kind, label) -> key(kind, view.press) {
            SmallAction(
                vm, PressGuard.Control(listOf(kind, view.press), hand = kind != RunActionKind.End, ends = kind == RunActionKind.End),
                // The core takes neither while the machine runs (web's runner).
                enabled = !run.busy && !(kind in FLOW_WAITS && ui.flowRunning()),
                label = label, tag = "recipe-act-${kind.string}",
            ) { if (remote) vm.hubRecipeAct(kind, view.press) else vm.recipeAct(kind, pressed = view.press) }
        } }
        if (offer != null) key(offer.runId, offer.stepId) {
            SmallAction(
                vm, PressGuard.Control(listOf(offer.runId, offer.stepId), ends = true),
                // Nor this one: "Finish steaming first".
                enabled = !run.busy && !ui.flowRunning(),
                label = "Don’t count that shot", tag = "recipe-detach", onTap = vm::recipeDetach,
            )
        }
    }
}

/** One of them, by [PressGuard]'s rules. */
@Composable
private fun SmallAction(vm: MainViewModel, control: PressGuard.Control, enabled: Boolean, label: String, tag: String, onTap: () -> Unit) = CremaButton(
    onClick = { if (vm.pressGuard.takes(tag, control)) onTap() },
    variant = CremaButtonVariant.Outlined,
    enabled = enabled,
    label = label,
    modifier = Modifier.pressOf(vm.pressGuard, tag, control).testTag(tag),
)

/** The live run's current step, when it is a Steam step. */
private val RecipeRunUi.steamStep: StepDetailSteamInner? get() = (current?.detail as? StepDetail.Steam)?.content?.takeIf { live }

internal fun MainUiState.jugName(id: String?): String? = containers.firstOrNull { it.id == id }?.name

/** "Oat · Small jug" for a Steam step: the core leaves its milk and jug to the shell's words. */
internal fun MainUiState.stepMilk(s: StepView): String? = (s.detail as? StepDetail.Steam)?.content?.let { stepMilkLine(it, jugName(it.vesselId)) }

/** The minute after a steam. Its buttons start steam, which would end hot
 *  water or a shot, so they show only while the DE1 is at rest. */
@Composable
private fun RunSteamAfter(vm: MainViewModel, ui: MainUiState) {
    val done = ui.steamDone()?.takeIf { ui.steamAtRest() } ?: return
    HorizontalDivider(Modifier.padding(vertical = 6.dp), color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.1f))
    vm.pressGuard.Shows(TOP_UP, done.topUp)
    SteamAfter(
        done,
        onTopUp = { if (vm.pressGuard.takes(TOP_UP, SET_TOP_UP)) vm.steamMilk.topUp() },
        onStart = { if (vm.pressGuard.takes(TOP_UP, START_TOP_UP)) vm.tapRecipeTopUpSteam() },
        topUpModifier = Modifier.pressOf(vm.pressGuard, TOP_UP, SET_TOP_UP),
        startModifier = Modifier.pressOf(vm.pressGuard, TOP_UP, START_TOP_UP),
    )
}

/** Before Start, what holds the recipe up. */
@Composable
internal fun RecipeStatusLines(ui: MainUiState) {
    RecipesOffLine(ui)
    StoppedLine(ui.recipeRun)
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

// ── The foot ──

/** Where the big button stands: a recipe's, or Coffee in its place ([PressGuard]). */
internal const val BIG_BUTTON = "big"
private val SOONER = PressGuard.Control("sooner")
private const val TOP_UP = "top up"
private val SET_TOP_UP = PressGuard.Control("top up")
private val START_TOP_UP = PressGuard.Control("start top up", starts = true)

/** What the foot's big button does now; None: nothing to press here. */
internal enum class RunFoot { Arm, Start, StartMachine, StartSteam, Wake, Next, Resume, MarkDone, Redo, Skip, Stop, Purge, None }

/** What became of a step the run lost track of, as the big button says it. */
private val RunFoot.recovers: Pair<RunActionKind, String>?
    get() = when (this) {
        RunFoot.MarkDone -> RunActionKind.MarkDone to "Mark done"
        RunFoot.Redo -> RunActionKind.Redo to "Redo"
        RunFoot.Skip -> RunActionKind.Skip to "Skip"
        else -> null
    }

/**
 * The big button (web's foot). Before the run moves it is Start: Arm arms
 * [recipe] and starts it in the same tap; an armed run's Start starts it (a
 * Shot or Hot water step's start goes to the machine). On a hand step it is
 * Next, on a paused run Resume, and a machine step that waits starts its flow,
 * a Steam step with its own Start steam (#856). A machine step the
 * run lost track of asks what became of it: Mark done, else Redo, else Skip. All of it only
 * with no flow to stop ([brewStop]), whatever the run or its step: this foot
 * is in Brew's place.
 */
internal fun runFoot(run: RecipeRunUi, recipeId: String): RunFoot {
    val view = run.view
    val step = run.current
    return when {
        view?.runId == null || view.recipeId != recipeId && !run.live -> RunFoot.Arm
        view.phase == RunPhase.Armed -> if (view.activeStep()?.startsWithRun == true) RunFoot.StartMachine else RunFoot.Start
        !run.live -> RunFoot.Arm
        view.phase == RunPhase.Paused -> RunFoot.Resume
        step?.group == StepGroup.Hand -> if (step.actions.next) RunFoot.Next else RunFoot.None
        step?.group == StepGroup.Machine && step.status == StepStatus.Current ->
            if (step.kind == StepKindName.Steam) RunFoot.StartSteam else RunFoot.StartMachine
        step?.actions?.markDone == true -> RunFoot.MarkDone
        step?.actions?.redo == true -> RunFoot.Redo
        step?.actions?.skip == true -> RunFoot.Skip
        else -> RunFoot.None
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

/** A press on it can start the DE1, now or as the recipe's first step. */
private val RunFoot.starts: Boolean get() = this == RunFoot.Arm || this == RunFoot.Start || startsStep

/** What the big button shows, for [press]'s run and step. Next and the like move a hand step. */
private fun RunFoot.control(press: Any?): PressGuard.Control =
    PressGuard.Control(listOf(this, press), starts = starts, hand = this == RunFoot.Next || this == RunFoot.Resume || recovers != null)

/**
 * The foot now: Brew's Stop, else [runFoot]. Under a steam only the group head
 * stops, a run has none: the card says what to do. While the DE1 sleeps, Wake
 * in place of a start that needs it: any start of a recipe that [needsDe1], or
 * a running recipe's machine step.
 */
internal fun MainUiState.recipeFoot(recipeId: String, needsDe1: Boolean): RunFoot = brewStop() ?: runFoot(recipeRun, recipeId).let {
    when {
        recipeRun.live && machineStateName == MachineState.Steam -> RunFoot.None
        de1Asleep && (if (recipeRun.live) it.startsStep else needsDe1) -> RunFoot.Wake
        else -> it
    }
}

/** [brewStop] can be tapped: as on Brew, a shot's needs the DE1 ready, and the other flows' don't. */
internal fun MainUiState.brewStopEnabled(): Boolean =
    bleState == De1BleManager.State.READY || !shotStarting && machineStateName != MachineState.Espresso

/** Coffee's Wake (#1299) in a recipe's foot: the same tap, which does nothing once the DE1 is awake. */
@Composable
private fun WakeButton(vm: MainViewModel, ui: MainUiState, modifier: Modifier, tag: String) =
    StartBrewButton(icon = "sun", enabled = true, modifier = modifier, label = ui.wakeLabel(), tag = tag, onClick = { vm.coffeeTap(CoffeeButton.Wake) })

/** The foot's controls in place of Coffee, never taller than it (56dp). */
@Composable
internal fun RecipeRunnerControls(vm: MainViewModel, ui: MainUiState, recipe: coffee.crema.ui.DocRecipe, modifier: Modifier = Modifier, fill: Boolean = false) {
    val run = ui.recipeRun
    // One tap makes the shot and its hot water (#864).
    val withWater = !run.live && rememberReadyView(vm, ui, recipe)?.waterFollow?.kind == WaterFollowKind.Ready
    val needsDe1 = remember(recipe.id, ui.brewLibrary) { vm.recipeNeedsDe1(recipe.id) }
    val foot = ui.recipeFoot(recipe.id, needsDe1)
    val press = run.view?.press
    // A start already asked for waits for the DE1.
    val enabled = !run.busy && !run.stopped && run.booted && ui.recipesOffLine() == null && !(foot.startsStep && run.view?.starting != null)
    val focus = LocalFocusManager.current
    // Before the run moves every Start is the same one, armed or not.
    val atRest = foot.starts && !run.live
    val control = foot.control(press).let { if (atRest) it.copy(id = "start ${recipe.id}") else it }
    vm.pressGuard.Shows(BIG_BUTTON, control.id, if (atRest) PressGuard.Kind.Rest else PressGuard.Kind.Run)
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
        val wide = (if (fill) Modifier.weight(2f) else Modifier).pressOf(vm.pressGuard, BIG_BUTTON, control)
        // Each label is its own button: a press never lands on one it didn't begin on.
        when (foot) {
            // Brew's Stop, whatever the runner is busy with. It outlasts a step
            // change: it is about the flow, not the step.
            RunFoot.Stop, RunFoot.Purge -> {
                // It keeps its place while the wand puffs: Hot water beside it would slide under a finger.
                val steam = ui.steamRun()?.takeIf { it.appStop && ui.mirror == null }
                if (steam != null) StartBrewButton(
                    icon = null, enabled = steam.canStopSooner && !steam.puffing, modifier = (if (fill) Modifier.weight(1f) else Modifier).pressOf(vm.pressGuard, "sooner", SOONER), label = "−5 s", tag = "recipe-sooner",
                    container = MaterialTheme.colorScheme.surfaceContainerHighest, content = MaterialTheme.colorScheme.onSurface,
                    onClick = vm.steamMilk::stopSooner,
                )
                key(foot) {
                    StartBrewButton(
                        icon = "stop",
                        enabled = ui.brewStopEnabled(),
                        modifier = wide,
                        label = foot.name,
                        tag = "recipe-stop",
                        container = StopContainer,
                        content = StopContent,
                        fits = RunFoot.Purge.name,
                        onClick = { vm.tapRecipeStop(foot) },
                    )
                }
            }
            // Only wakes the DE1: the recipe waits, whatever the runner is busy with.
            RunFoot.Wake -> key(foot) { WakeButton(vm, ui, wide, tag = "recipe-wake") }
            RunFoot.None -> Unit
            // Its run and step too: the next cup's Start, or the next step's, is another button.
            RunFoot.Arm, RunFoot.Start, RunFoot.StartMachine, RunFoot.StartSteam, RunFoot.Next, RunFoot.Resume, RunFoot.MarkDone, RunFoot.Redo, RunFoot.Skip -> key(foot, press, recipe.id) { StartBrewButton(
                icon = when (foot) {
                    RunFoot.StartSteam -> "cloud"
                    RunFoot.Next -> "arrow-right"
                    RunFoot.Resume -> "play"
                    RunFoot.MarkDone, RunFoot.Redo, RunFoot.Skip -> null
                    else -> methodIcon(recipe.method)
                },
                enabled = enabled,
                modifier = wide,
                label = when {
                    foot == RunFoot.StartSteam -> "Start steam"
                    foot == RunFoot.Next -> "Next"
                    foot == RunFoot.Resume -> "Resume"
                    foot.recovers != null -> foot.recovers?.second.orEmpty()
                    withWater && (foot == RunFoot.Arm || foot == RunFoot.StartMachine) -> "Start shot + water"
                    !run.live && run.finishedOf(recipe.id) != null -> "Start again"
                    else -> "Start"
                },
                tag = "recipe-main",
                onClick = {
                    if (vm.pressGuard.takes(BIG_BUTTON, control)) {
                        focus.clearFocus() // A dose still being typed goes first.
                        when (foot) {
                        RunFoot.Arm -> vm.recipeStart(recipe.id)
                        RunFoot.Start -> vm.recipeAct(RunActionKind.Start, pressed = press)
                        // A flow on the DE1: the core refuses it, a message.
                        RunFoot.StartMachine, RunFoot.StartSteam -> vm.recipeAct(RunActionKind.StartMachine, pressed = press)
                        RunFoot.Next -> vm.recipeAct(RunActionKind.Next, pressed = press)
                        RunFoot.Resume -> vm.recipeAct(RunActionKind.Resume, pressed = press)
                        RunFoot.MarkDone, RunFoot.Redo, RunFoot.Skip -> foot.recovers?.let { (kind) -> vm.recipeAct(kind, pressed = press) }
                        RunFoot.Stop, RunFoot.Purge, RunFoot.Wake, RunFoot.None -> Unit
                        }
                    }
                },
            ) }
        }
    }
}
