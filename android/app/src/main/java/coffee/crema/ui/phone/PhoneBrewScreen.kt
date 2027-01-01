package coffee.crema.ui.phone

import coffee.crema.ui.brewDose
import coffee.crema.ui.coffeeButton
import coffee.crema.core.CoffeeButton
import coffee.crema.ui.brewlog.StopContainer
import coffee.crema.ui.brewlog.StopContent
import coffee.crema.ui.onRecipeShot
import coffee.crema.ui.rememberVessel
import coffee.crema.ui.steamDone
import coffee.crema.ui.steamRun
import coffee.crema.ui.tileVessel
import coffee.crema.ui.components.scaleUp
import coffee.crema.ui.components.recordPressShown
import coffee.crema.ui.components.rememberPressShown
import coffee.crema.ui.components.rememberVesselSheet
import coffee.crema.ui.picksVessels
import coffee.crema.ui.components.VesselSheets
import coffee.crema.ui.components.VesselSheet
import coffee.crema.ui.components.VesselChip
import coffee.crema.core.VesselReadout
import coffee.crema.core.ScaleRole
import androidx.compose.foundation.combinedClickable
import coffee.crema.ui.coreJson
import coffee.crema.ui.weightChipInput
import coffee.crema.ui.components.EmptyBagBanner
import coffee.crema.ui.LiveReadouts
import coffee.crema.ui.LiveTelemetry
import coffee.crema.ui.weightReadout
import kotlinx.coroutines.flow.StateFlow
import coffee.crema.ui.UNKNOWN_VALUE
import coffee.crema.ui.awaitingHubValues
import coffee.crema.ui.Measurement
import coffee.crema.ui.fmt
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.beans.beanDaysOffRoast
import coffee.crema.beans.isFrozen
import coffee.crema.history.beanLabel
import coffee.crema.history.effectiveGrindSetting
import coffee.crema.ui.convertPressure
import coffee.crema.ui.convertTemp
import coffee.crema.ui.convertVolume
import coffee.crema.ui.convertWeight
import coffee.crema.ui.formatTankLevel
import coffee.crema.ui.formatRatio
import coffee.crema.ui.formatTemp
import coffee.crema.ui.formatWeight
import coffee.crema.ui.freshnessColor
import coffee.crema.ui.stopIcon
import coffee.crema.ui.stopText
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.MachineState
import coffee.crema.ui.BrewReadiness
import coffee.crema.ui.brewReadiness
import coffee.crema.ui.HeatingAmber
import coffee.crema.ui.PhoneTtrExtras
import coffee.crema.ui.PhoneHeatingBadge
import coffee.crema.ui.offersReadyNotify
import coffee.crema.core.ModeTargets
import coffee.crema.core.Pump
import coffee.crema.core.Transition
import coffee.crema.core.celsiusToFahrenheit
import coffee.crema.core.estimatedShotSecondsJson
import coffee.crema.ui.modeLabel
import coffee.crema.ui.modeRunningSub
import coffee.crema.ui.modeTargetSeconds
import coffee.crema.core.steamAtTemperature
import coffee.crema.core.groupAtTemperature
import coffee.crema.core.machineNotReady
import coffee.crema.ui.hotWaterCompactAmount
import coffee.crema.ui.rememberModeTargets
import coffee.crema.profiles.CremaProfile
import coffee.crema.profiles.rankProfilesForPicker
import kotlinx.serialization.json.Json
import coffee.crema.beans.rankBeansForPicker
import coffee.crema.ui.MainUiState
import coffee.crema.ui.cupSteam
import coffee.crema.ui.hasCupChanges
import coffee.crema.ui.effectivePreinf
import coffee.crema.ui.activeBag
import coffee.crema.ui.activeGrinder
import coffee.crema.ui.brewGrindView
import coffee.crema.ui.grindHeaderText
import coffee.crema.ui.gate
import coffee.crema.ui.liveGrinders
import coffee.crema.ui.unsavedGrindExplanation
import coffee.crema.ui.wakeLabel
import coffee.crema.ui.probeButtonLine
import coffee.crema.ui.hubLinkDown
import coffee.crema.ui.phoneRecipeRows
import coffee.crema.ui.pickerDocRecipes
import coffee.crema.ui.pickerHub
import coffee.crema.ui.hubRunShown
import coffee.crema.ui.hubShotSteps
import coffee.crema.ui.runLive
import coffee.crema.ui.remoteBrewCue
import coffee.crema.ui.remoteHubLabel
import coffee.crema.ui.activeProfile
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.selectedRecipe
import coffee.crema.ui.runnerRecipe
import coffee.crema.ui.brewPickLock
import kotlin.math.roundToInt
import androidx.compose.ui.platform.testTag
import coffee.crema.ui.WaterPourText
import coffee.crema.ui.brewlog.BIG_BUTTON
import coffee.crema.ui.brewlog.LocalDoseChip
import coffee.crema.ui.brewlog.LocalOpenQuick
import coffee.crema.ui.brewlog.PressGuard
import coffee.crema.ui.brewlog.quickControlsShown
import coffee.crema.ui.cupShot
import coffee.crema.ui.brewlog.Covered
import coffee.crema.ui.brewlog.Shows
import coffee.crema.ui.brewlog.pressOf
import coffee.crema.ui.brewlog.OnPage
import coffee.crema.ui.brewlog.watchPresses
import coffee.crema.ui.doseReadingG
import coffee.crema.ui.doseScaleUp
import coffee.crema.ui.effectiveBrew
import coffee.crema.ui.finishedOf
import coffee.crema.ui.waterRunning
import coffee.crema.ui.refillSoon
import coffee.crema.ui.components.*
import coffee.crema.ui.phone.components.*
import coffee.crema.ui.screens.CanvasProfilePreview
import coffee.crema.ui.screens.CanvasShotChart
import coffee.crema.ui.screens.EnlargeableChart
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono

/*
 * PhoneBrewScreen — the handset hero (port of prototype/phone/phone-brew.jsx
 * BrewIdle + BrewRefinedA2), wired to LIVE state.
 *
 * Two states, switched by the shot lifecycle:
 *  • RESTING — profile/bean strip, ready hero (plan curve + targets), machine
 *    readiness strip, last-shot peek, mode cluster + Coffee.
 *  • RUNNING — same strip, compact timer + yield bar, four dual-channel chips
 *    (they ARE the chart legend), the live chart, mode cluster + Stop.
 *
 * Top bar: sliders → Quick Controls sheet · bluetooth → Devices sheet · gear →
 * Settings · kebab → profile overflow. The strip opens the profile/bean swap
 * dropdown anchored beneath it.
 */
@Composable
fun PhoneBrewScreen(
    vm: MainViewModel,
    onNav: (String) -> Unit,
    onConnect: (String) -> Unit,
    /** Opens Settings on a section. */
    onSettings: (String) -> Unit = { onNav("settings") },
) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    // This cup's chip and ready-card lines (#662), from the core.
    val cupView = remember(ui.resolvedCup, ui.brewDose(), ui.cupShot(), ui.steamMilk.view?.step, ui.recipeRun.steam, ui.brewGrindView(), ui.tempUnit, ui.weightUnit, ui.activeProfileId, ui.lastShot) { vm.cupView() }
    val flowCalUi by vm.flowCal.ui.collectAsStateWithLifecycle()
    val connected = ui.bleState == De1BleManager.State.READY
    val scaleConnected = ui.scaleState == ScaleBleManager.State.READY
    val active = ui.activeProfile()
    val activeBean = ui.beans.firstOrNull { it.id == ui.activeBeanId }
    val running = ui.shotInProgress
    val espressoActive = ui.machineStateName == MachineState.Espresso
    // The container on each scale (#670): its picker and ledger.
    val vesselSheet = rememberVesselSheet(ui)
    VesselSheets(
        vm, ui, vesselSheet.shown,
        onTare = { role -> if (role == ScaleRole.Dose) vm.tareDoseScale() else vm.tapToTare() },
        onEdit = { vm.openDevicesTab("scale"); onNav("scale") },
        onClose = { vesselSheet.sheet = null },
    )
    // Brew's mode follows the selection (brew-modes §2): a recipe is Manual.
    val manualRecipe = ui.selectedRecipe()
    // The runner brews any recipe, one with no hand-brew form too (#1066).
    val runnerRecipe = ui.runnerRecipe()
    val manual = runnerRecipe != null
    // Its shot shows on the espresso page (#856, X56), with the step's own targets.
    val shotSteps = coffee.crema.ui.brewlog.rememberRecipeShot(vm, ui, runnerRecipe)
    val recipeShot = shotSteps != null
    // On a remote, the hub's run (#859). Its shot keeps the espresso page.
    val hubRun = ui.hubRunShown()
    val hubPage = hubRun?.takeIf { !manual && !running }

    val quick = coffee.crema.ui.brewlog.rememberQuickSheet(vm, ui)
    vm.pressGuard.OnPage()
    var devicesOpen by rememberDevicesSheetOpen(ui)
    var menuOpen by remember { mutableStateOf(false) }
    var swapOpen by remember { mutableStateOf(false) }

    Scaffold(
        topBar = {
            CremaPhoneTopBar(
                title = "Brew",
                actions = listOfNotNull(
                    // As on the tablet: for a recipe, its shot (X91) and its Steam step to come (#1207).
                    BarAction("sliders-horizontal", onClick = quick::open).takeIf { ui.quickControlsShown() },
                    BarAction(if (connected) "bluetooth-connected" else "bluetooth", accent = connected) { devicesOpen = true },
                    BarAction("gear-six") { onNav("settings") },
                    BarAction("dots-three-vertical") { menuOpen = true },
                ),
            )
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { inner ->
        Column(
            Modifier
                .padding(inner)
                .fillMaxSize()
                .watchPresses(vm.pressGuard)
                .padding(horizontal = CremaEdge)
                .padding(top = 2.dp, bottom = 10.dp),
            verticalArrangement = Arrangement.spacedBy(9.dp),
        ) {
            // ── Tappable profile / bean strip + anchored swap dropdown ───────
            Box {
                // Freshness rides the TOP row as the tablet/web pip + label
                // ("● 20d off roast", coloured by freshness band), which frees
                // the meta line below for grind-at-a-glance (issue #16).
                val frozen = activeBean?.isFrozen == true
                val daysOff = activeBean?.let { beanDaysOffRoast(it) }
                ProfileStrip(
                    // Manual: "‹recipe› · ‹method›" over the bean line (§2).
                    title = manualRecipe?.let { "${it.name.trim()} · ${coffee.crema.brew.methodLabel(it.method)}" }
                        ?: runnerRecipe?.let { r -> listOfNotNull(r.name.trim().ifEmpty { "Untitled recipe" }, r.methodName).joinToString(" · ") }
                        ?: hubRun?.recipeName?.trim()?.takeIf { it.isNotEmpty() }
                        ?: active?.name ?: "No profile loaded",
                    // Remembered (review #37): the lines do list scans + joins,
                    // and this strip recomposes on every UI-state change.
                    beanLine = if (hubRun != null) listOfNotNull("On ${ui.remoteHubLabel()}", active?.name).joinToString(" · ") else remember(
                        ui.activeBeanId, ui.beans, ui.roasters, ui.mirroredBeanSummary,
                    ) { beanLine(ui) },
                    // "Grind 480 μm · Motto 80" (#488): the grind with its unsaved-grind
                    // marker, then the active grinder (board PhoneGrindUnsavedRest).
                    specLine = beanSpecLine(ui),
                    specMarker = ui.brewGrindView().marker?.let { m -> { coffee.crema.ui.components.UnsavedGrindMarker(m, ui.unsavedGrindExplanation()) } },
                    specSuffix = ui.activeGrinder()?.name?.let { " · $it" },
                    freshLabel = when {
                        activeBean == null -> null
                        frozen -> "Frozen"
                        else -> daysOff?.let { "${it}d off roast" }
                    },
                    freshColor = freshnessColor(frozen, activeBean?.roastLevel?.toInt(), daysOff),
                    onClick = { swapOpen = true },
                )
                if (swapOpen) {
                    val recentRecipes = remember(ui.brewRecipes, ui.builtinRecipes, ui.hiddenBuiltinRecipes, ui.lastRecipeByMethod, manualRecipe?.id) {
                        coffee.crema.ui.brewlog.recentBrewRecipes(ui, manualRecipe?.id)
                    }
                    SwapDropdown(
                        ui = ui,
                        // A remote picks the hub's recipes, never its own (O1).
                        recipes = if (ui.pickerHub() != null) emptyList() else recentRecipes,
                        docRecipes = ui.pickerDocRecipes(),
                        selectedRecipeId = runnerRecipe?.id ?: manualRecipe?.id ?: hubRun?.recipeId,
                        pickLock = ui.brewPickLock(),
                        onPickRecipe = { vm.pickRecipe(it); swapOpen = false },
                        onAllRecipes = { swapOpen = false; onNav(coffee.crema.ui.NavRestore.PROFILES_RECIPES) },
                        // Brew's picker: the one place a profile pick leaves Manual (§2).
                        onSelectProfile = { vm.pickProfile(it); swapOpen = false },
                        onSelectBean = { vm.setActiveBean(it); swapOpen = false },
                        onAllProfiles = { swapOpen = false; onNav(coffee.crema.ui.NavRestore.PROFILES_ONLY) },
                        onAllBeans = { swapOpen = false; onNav("beans") },
                        onSelectGrinder = { vm.setActiveGrinder(it); swapOpen = false },
                        onManageGrinders = { swapOpen = false; vm.openDevicesTab("grinder"); onNav("scale") },
                        followControls = { coffee.crema.ui.components.GrinderFollowControls(vm, ui) },
                        lastGrinds = { id -> vm.lastGrindsForBag(id) },
                        onDismiss = { swapOpen = false },
                        recipeNotice = {
                            coffee.crema.ui.brewlog.RecipeMigrationNotice(
                                ui.recipeMigrationNotice,
                                onDismiss = vm::dismissRecipeMigrationNotice,
                                modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                            )
                        },
                    )
                }
            }
            // Under the strip, as on the tablet: over it, it hid the profile's name.
            // With a hand brew's dose stepper it is in that heading, where it moves nothing.
            val chipShown = coffee.crema.ui.brewlog.cupChipShown(vm, ui, cupView, manual, runnerRecipe, hubPage)
            val chipInDose = (hubPage != null || runnerRecipe != null && !recipeShot) && coffee.crema.ui.brewlog.doseStepperOn(ui, runnerRecipe, hubPage)
            val doseChip: (@Composable () -> Unit)? = if (chipInDose) { { if (chipShown) coffee.crema.ui.components.CupChip(cupView, ui, vm) } } else null
            if (chipShown && doseChip == null) coffee.crema.ui.components.CupChip(cupView, ui, vm, Modifier.padding(horizontal = 4.dp))

            EmptyBagBanner(ui, onSelectBag = vm::setActiveBean, Modifier.padding(vertical = 4.dp))

            // Service-mode status banner (steam / hot water / flush) — the
            // steaming timer the web head pill shows: live elapsed vs the
            // firmware timeout, measured temp, progress bar, and a Stop.
            val mode = if (running) null else modeLabel(ui.machineStateName)
            val steamRun = ui.steamRun()
            // A recipe's lead card or Done card has the minute after a steam (#856).
            val recipeSteam = runnerRecipe != null && !recipeShot && (ui.recipeRun.live || ui.recipeRun.finishedOf(runnerRecipe.id) != null)
            // A recipe's page has its own card for the water and the steam, and the foot their Stop.
            val leads = runnerRecipe != null && !recipeShot || hubPage != null && runLive(hubPage)
            if (leads && (ui.machineStateName == MachineState.Steam || ui.machineStateName == MachineState.HotWater)) Unit
            else if (mode != null && steamRun != null) {
                // Steam from milk weight (#848): when it stops, −5 s and Stop.
                LiveReadouts(vm.live) { live ->
                    SteamRunCard(ui, steamRun, live.modeElapsedMs, wide = false, onStopSooner = vm.steamMilk::stopSooner, onStop = vm::stopShot)
                }
            } else if (mode != null) {
                LiveReadouts(vm.live) { live ->
                    ModeStatusBanner(
                        label = mode,
                        elapsedMs = live.modeElapsedMs,
                        targetS = modeTargetSeconds(ui.machineStateName, rememberModeTargets(ui), ui.hotWaterTarget) ?: 0f,
                        // Steam shows the steam-heater temp; hot water / flush show
                        // the group-head temp (web headStatusMeta parity).
                        tempLabel = when (ui.machineStateName) {
                            MachineState.Steam -> live.steamTemp?.let { formatTemp(it, ui.tempUnit) }
                            else -> live.headTemp?.let { formatTemp(it, ui.tempUnit) }
                        },
                        color = when (ui.machineStateName) {
                            MachineState.Steam -> CremaTheme.telemetry.modeSteam
                            MachineState.HotWater -> CremaTheme.telemetry.modeWater
                            else -> CremaTheme.telemetry.modeFlush
                        },
                        onStop = vm::stopShot,
                        water = ui.waterRunning(live),
                    )
                }
            }

            if (mode == null && !running && !recipeShot && !(recipeSteam && ui.steamDone() != null)) SteamRestingCard(ui, wide = false, onTopUp = vm.steamMilk::topUp, onCalibrate = vm.steamMilk::openCalibration)

            // The espresso page has no banner of its own for a lost hub.
            if (hubRun != null && hubPage == null && ui.hubLinkDown()) coffee.crema.ui.brewlog.HubRunBanner(ui)
            if (hubPage != null) CompositionLocalProvider(LocalDoseChip provides doseChip, LocalOpenQuick provides quick::open) {
                coffee.crema.ui.brewlog.HubRunBody(vm, ui, hubPage, wide = false, modifier = Modifier.weight(1f))
            } else if (runnerRecipe != null && !recipeShot) CompositionLocalProvider(LocalDoseChip provides doseChip, LocalOpenQuick provides quick::open) {
                // The recipe runner (R12).
                coffee.crema.ui.brewlog.RecipeRunnerBody(vm, ui, runnerRecipe, wide = false, modifier = Modifier.weight(1f), onNav = onNav, onSettings = onSettings)
            } else if (running || recipeShot) {
                LiveReadouts(vm.live) { live ->
                    RunningBody(
                        ui = if (recipeShot) ui.onRecipeShot() else ui, live = live, modifier = Modifier.weight(1f),
                        steps = { (shotSteps ?: ui.hubShotSteps())?.let { coffee.crema.ui.brewlog.RecipeShotSteps(vm, ui, it, phone = true) } },
                        flowChip = { coffee.crema.ui.components.FlowCalChip(flowCalUi.view, compact = true, onOpen = vm.flowCal::open) },
                        behind = vm.behindShot,
                        behindLabel = { coffee.crema.ui.components.BehindLabel(vm, ui, wide = false, Modifier.padding(start = 10.dp, end = 10.dp, top = 8.dp)) },
                    )
                }
            } else {
                // The status card (machine error → can't start → maintenance
                // due), under the tiles, at rest only: not while a mode runs.
                val status = if (mode != null) null else brewStatusOf(
                    ui.machineError, ui.shotStartError, ui.maintenanceReadout, ui.maintenanceDismissed,
                    flowCalibration = coffee.crema.ui.components.flowCalStatusDetail(flowCalUi.view),
                    shotStartConnect = ui.shotStartConnect,
                )
                RestingBody(
                    ui = ui,
                    live = vm.live,
                    status = status,
                    onOpenMaintenance = { onNav("settings") },
                    onOpenFlowCalibration = { flowCalUi.view?.activeProfileId?.let(vm.flowCal::open) },
                    onConnectScale = { vm.dismissShotStartError(); onConnect("scale") },
                    onRequestReady = vm::requestReadyNotification,
                    cupLines = { coffee.crema.ui.components.CupLines(cupView, ui, vm) },
                    onDismissStatus = {
                        when (status) {
                            is BrewStatus.StartBlocked -> vm.dismissShotStartError()
                            is BrewStatus.MaintenanceDue -> vm.dismissMaintenance()
                            else -> Unit
                        }
                    },
                    active = active,
                    connected = connected,
                    onOpenLastShot = { id -> vm.openShotInHistory(id); onNav("history") },
                    onRate = { id, r -> vm.updateShot(id, r, vm.historyRow(id)?.notes ?: "") },
                    onStartFromShot = { id -> vm.startFromShot(id) },
                    onTareScale = vm::tapToTare,
                    onTareDose = vm::tareDoseScale,
                    onChip = { role, vessel -> coffee.crema.ui.components.onVesselChip(vm, ui, role, vessel) { vesselSheet.open(VesselSheet.Kind.PICKER, role) } },
                    onHold = if (!ui.picksVessels) null else { role -> vesselSheet.open(VesselSheet.Kind.PICKER, role) },
                    onConnectThrough = vm::switchToSecondary,
                    loadShot = vm::loadShot,
                    historyRow = vm::historyRow,
                    lastMachineShotOf = vm::lastMachineShotOf,
                    modifier = Modifier.weight(1f),
                )
            }

            // ── Foot: mode cluster + Coffee/Stop ─────────────────────────────
            // Manual: Steam, Water and Flush go, and Start brew takes Coffee's place (§3).
            if (runnerRecipe != null) coffee.crema.ui.brewlog.RecipeRunnerControls(
                vm = vm,
                ui = ui,
                recipe = runnerRecipe,
                modifier = Modifier.fillMaxWidth().messageAnchor(MessageAnchorSlot.Controls),
                fill = true,
            ) else LiveReadouts(vm.live) { live ->
                ModeCluster(
                    // A temporary message's card sits just above this row.
                    modifier = Modifier.messageAnchor(MessageAnchorSlot.Controls),
                    machineStateName = ui.machineStateName,
                    modeElapsedMs = live.modeElapsedMs,
                    targets = rememberModeTargets(ui),
                    hotWaterTarget = ui.hotWaterTarget,
                    volumeUnit = ui.volumeUnit,
                    targetsKnown = !ui.awaitingHubValues,
                    tempUnit = ui.tempUnit,
                    connected = connected,
                    pressGuard = vm.pressGuard,
                    // X60: each acts on what it showed when touched (Stop or its start).
                    onSteam = { stop -> vm.modeTap(MachineState.Steam, stop) },
                    onWater = { stop -> vm.modeTap(MachineState.HotWater, stop) },
                    onFlush = { stop -> vm.modeTap(MachineState.HotWaterRinse, stop) },
                    steamTemp = live.steamTemp,
                    steamProbeSub = ui.probeButtonLine(phone = true),
                    water = ui.waterRunning(live),
                    machineSubstate = ui.machineSubstate,
                )
            }
            // Stop also cancels a start still pending (05 F2).
            val stoppable = espressoActive || ui.shotStarting
            if (hubPage != null && !stoppable) coffee.crema.ui.brewlog.HubRunFoot(vm, ui, hubPage, Modifier.fillMaxWidth(), fill = true)
            else if (!manual) CoffeeCta(
                shows = ui.coffeeButton(),
                wakeLabel = ui.wakeLabel(),
                uploading = ui.profileUploading,
                enabled = connected,
                onTap = vm::coffeeTap,
                guard = vm.pressGuard,
            )
        }
    }

    if (quick.shows(ui)) {
        vm.pressGuard.Covered()
        CompositionLocalProvider(coffee.crema.ui.components.LocalSheetDrafts provides quick.drafts) {
        PhoneQuickSheet(
            ui = ui,
            active = active,
            vm = vm,
            onDismiss = quick::close,
        )
        }
    }
    if (devicesOpen) {
        PhoneDevicesSheet(
            ui = ui,
            connected = connected,
            scaleConnected = scaleConnected,
            onConnect = onConnect,
            onForgetDe1 = vm::forgetDe1,
            onForgetScale = vm::forgetScale,
            onForgetDoseScale = vm::forgetDoseScale,
            onMirrorFrom = { host, port -> vm.switchToSecondary(host, port); devicesOpen = false },
            onStopMirroring = { vm.switchToNormal(); devicesOpen = false },
            onConnectDirectly = { vm.connectDirectly(); devicesOpen = false },
            onPairAgain = { vm.pairAgain(); devicesOpen = false },
            onAllowLocalNetwork = vm::requestLocalNetwork,
            onRetry = vm::retryReconnectNow,
            onDismiss = { devicesOpen = false },
            grinder = remember(vm) { vm.grinderDeviceHooks() },
        )
    }
    if (menuOpen) {
        CremaOverflowSheet(
            title = active?.name ?: "Brew",
            items = buildList {
                add(SheetItem("pencil-simple", "Edit profile") {
                    when {
                        active == null -> vm.startNewProfile(coffee.crema.core.SaveOrigin.Brew)
                        active.source == "custom" -> vm.startEditProfile(active.id, coffee.crema.core.SaveOrigin.Brew)
                        else -> vm.duplicateProfile(active.id, coffee.crema.core.SaveOrigin.Brew)
                    }
                    onNav("profile-edit")
                })
                add(SheetItem("shapes", "Browse profile library") { onNav("profiles") })
                if (ui.hasCupChanges() || ui.cupSteam()?.run { isSet && gate.editable } == true) {
                    add(SheetItem("arrow-counter-clockwise", "Reset changes to saved", sub = "Clear this cup's changes") { vm.resetQuickControls() })
                }
                add(SheetItem(divider = true))
                add(
                    SheetItem(
                        // Match the web + tablet PowerButton: while the machine is
                        // disconnected, show the "plugs" disconnect symbol, NOT the
                        // sleep-machine moon (which read as "asleep" even with no
                        // DE1). Only once connected does the icon reflect asleep
                        // (sun → wake) vs awake (moon → sleep).
                        icon = when {
                            !connected -> "plugs"
                            ui.machineStateName == MachineState.Sleep -> "sun"
                            else -> "moon"
                        },
                        label = if (connected && ui.machineStateName == MachineState.Sleep) "Wake machine" else "Sleep machine",
                        sub = if (connected) null else "Connect the DE1 first",
                    ) { if (connected) { if (ui.machineStateName == MachineState.Sleep) vm.wake() else vm.sleep() } },
                )
            },
            onDismiss = { menuOpen = false },
        )
    }
}

/** "Roaster · Bean" strip middle row, or a quiet fallback. Freshness rides
 *  the TOP row as the colour pip; grind + grinder ride [beanSpecLine]. */
internal fun beanLine(ui: MainUiState): String {
    // Mirroring a primary whose active bean isn't in our library (issue 05): show
    // the summary the primary sent so the chip isn't blank.
    val bean = ui.beans.firstOrNull { it.id == ui.activeBeanId }
        ?: return ui.mirroredBeanSummary ?: "No bean selected"
    val roaster = ui.roasters.firstOrNull { it.id == bean.roasterId }?.name
    return listOfNotNull(roaster, bean.name).joinToString(" · ")
}

/** The strip's bottom row's grind (#488): "Grind 480 μm", Brew's grind on
 *  the active grinder's scale; the grinder's name follows it ([ProfileStrip]'s
 *  suffix), after the unsaved-grind marker. Null with neither a grind nor a grinder. */
internal fun beanSpecLine(ui: MainUiState): String? {
    val view = ui.brewGrindView()
    return if (view.value != null || ui.activeGrinder() != null) ui.grindHeaderText() else null
}

// ── Profile strip (proto .pf-profilestrip) ───────────────────────────────────
@Composable
internal fun ProfileStrip(
    /** The top-row title — Brew passes the loaded profile's name; the shot
     *  detail passes the shot's recorded profile (issue #16 round 4). */
    title: String,
    /** Middle row — the bean itself ("Roaster · Bean"). */
    beanLine: String,
    /** Bottom row — grind + grinder, slightly fainter (the tablet/web
     *  .bh-spec tier); its own row so neither line ellipsizes the other
     *  (user direction: the single line cut off on phone widths). */
    specLine: String? = null,
    /** After [specLine]: Brew's unsaved-grind marker (#488), then [specSuffix] (" · Motto 80"). */
    specMarker: (@Composable () -> Unit)? = null,
    specSuffix: String? = null,
    /** "Nd off roast" / "Frozen", or null when the roast date is unknown —
     *  rendered as the tablet/web colour pip + label on the TOP row. */
    freshLabel: String?,
    freshColor: Color,
    onClick: () -> Unit,
) {
    Surface(
        onClick = onClick,
        shape = MaterialTheme.shapes.medium,
        color = MaterialTheme.colorScheme.surfaceContainer,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(
            Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        title,
                        style = MaterialTheme.typography.bodyLarge.copy(fontSize = 17.sp, fontWeight = FontWeight.Medium),
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    // Freshness pip + label, right-aligned — the tablet header's
                    // .bh-eyebrow-row chip (8 dp dot, freshness-band colour).
                    if (freshLabel != null) {
                        Box(Modifier.size(8.dp).clip(CircleShape).background(freshColor))
                        Text(freshLabel, style = MaterialTheme.typography.labelSmall, color = freshColor, maxLines = 1)
                    }
                }
                Text(
                    beanLine,
                    style = TextStyle(fontFamily = JetBrainsMono, fontSize = 12.5.sp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                if (specLine != null) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(
                            specLine,
                            style = TextStyle(fontFamily = JetBrainsMono, fontSize = 12.5.sp),
                            color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.75f),
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                        specMarker?.invoke()
                        if (specSuffix != null) {
                            Text(
                                specSuffix.removePrefix(" · ").let { if (specMarker != null) "· $it" else "· $it" },
                                style = TextStyle(fontFamily = JetBrainsMono, fontSize = 12.5.sp),
                                color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.75f),
                                maxLines = 1, overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f, fill = false),
                            )
                        }
                    }
                }
            }
            PhIcon("caret-down", sizeDp = 18, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

// ── Swap dropdown (proto .pf-dd) — profiles w/ sparks + beans w/ avatars ─────
/** How many rows each section of the dropdown shows before its "All …" / "n more" link. */
private const val DD_RECENT = 3

/**
 * The strip's dropdown (brew-modes owner revision; boards PhoneSearchSections,
 * PhoneSearchResults): a search box first, then ESPRESSO PROFILES and MANUAL
 * RECIPES (three recent each, with "All …"), then Bean and Grinder as before.
 * Typing searches all four at once, grouped by type, matches highlighted;
 * ✕ goes back to the sections. Picking a profile is Espresso, a recipe Manual.
 * The lock (§4) disables rows, the sections stay.
 */
@Composable
private fun SwapDropdown(
    ui: MainUiState,
    onSelectProfile: (String) -> Unit,
    onSelectBean: (String) -> Unit,
    onAllProfiles: () -> Unit,
    onAllBeans: () -> Unit,
    onDismiss: () -> Unit,
    onSelectGrinder: (String?) -> Unit = {},
    onManageGrinders: () -> Unit = {},
    /** Follow mode's controls under the Grinder head (grinder-ble §5). */
    followControls: @Composable () -> Unit = {},
    lastGrinds: (String) -> List<coffee.crema.core.LastGrind> = { emptyList() },
    /** The recipes, most recent first. */
    recipes: List<coffee.crema.core.BrewRecipe> = emptyList(),
    /** The recipes with no hand-brew form (#1066), after [recipes]. */
    docRecipes: List<coffee.crema.ui.DocRecipe> = emptyList(),
    selectedRecipeId: String? = null,
    pickLock: coffee.crema.core.BrewPickLock? = null,
    onPickRecipe: (String) -> Unit = {},
    onAllRecipes: () -> Unit = {},
    /** The migration notice at the top of the Recipes section (§5.2). */
    recipeNotice: @Composable () -> Unit = {},
) {
    val ddWidth = coffee.crema.ui.windowContentDpSize().width - CremaEdge * 2
    var query by remember { mutableStateOf("") }
    val q = query.trim()
    CremaAnchoredPopup(expanded = true, onDismiss = onDismiss) {
        Surface(
            shape = RoundedCornerShape(CremaCardSpec.phoneRadius),
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
            shadowElevation = 18.dp,
            modifier = Modifier.width(ddWidth).heightIn(max = 560.dp),
        ) {
            Column(Modifier.padding(8.dp)) {
                DdSearchField(query, onQueryChange = { query = it })
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    if (pickLock != null) {
                        Text(
                            pickLock.note,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp).testTag("brew-pick-lock"),
                        )
                    }
                    val visibleProfiles = rankProfilesForPicker(ui.profiles.filter { it.id !in ui.hiddenProfileIds }, ui.activeProfileId)
                    val liveBeans = remember(ui.beans, ui.activeBeanId) { rankBeansForPicker(ui.beans.filter { it.archivedAt == null }, ui.activeBeanId) }
                    val bag = ui.activeBag()
                    val bagGrinds = remember(bag?.id, ui.history.version) { bag?.let { lastGrinds(it.id) }.orEmpty() }
                    val grinderRows = coffee.crema.ui.grinderPickRows(ui.liveGrinders, bag, bagGrinds)
                    val activeGrinder = ui.activeGrinder()
                    val grinderGate = ui.gate(coffee.crema.settings.Setting.ACTIVE_GRINDER)
                    val inManual = selectedRecipeId != null
                    val profileRow: @Composable (CremaProfile) -> Unit = { p ->
                        DdProfileRow(p, ui, active = p.id == ui.activeProfileId && !inManual, enabled = pickLock == null, query = q) { onSelectProfile(p.id) }
                    }
                    val recipeRow: @Composable (coffee.crema.core.BrewRecipe) -> Unit = { r ->
                        DdRecipeRow(r, active = r.id == selectedRecipeId, enabled = pickLock?.recipesLocked != true, query = q) { onPickRecipe(r.id) }
                    }
                    val docRow: @Composable (coffee.crema.ui.DocRecipe) -> Unit = { r ->
                        DdDocRecipeRow(r, active = r.id == selectedRecipeId, enabled = pickLock?.recipesLocked != true, query = q) { onPickRecipe(r.id) }
                    }
                    // The search's one Recipes group holds both kinds.
                    val anyRecipeRow: @Composable (Any) -> Unit = { r ->
                        when (r) {
                            is coffee.crema.core.BrewRecipe -> recipeRow(r)
                            is coffee.crema.ui.DocRecipe -> docRow(r)
                        }
                    }
                    val beanRow: @Composable (coffee.crema.core.Bean) -> Unit = { b ->
                        DdBeanRow(b, ui, active = b.id == ui.activeBeanId, query = q) { onSelectBean(b.id) }
                    }
                    if (q.isEmpty()) {
                        // Recipes, then Profiles (recipes-unified §5.2). On a
                        // remote the hub's, all it sends (#859).
                        val hub = ui.pickerHub()
                        if (hub != null) {
                            coffee.crema.ui.components.RemotePickerCaption(ui, Modifier.padding(horizontal = 8.dp, vertical = 4.dp))
                            if (docRecipes.isNotEmpty()) {
                                Eyebrow("Recipes · on $hub", modifier = Modifier.padding(horizontal = 8.dp, vertical = 8.dp))
                                docRecipes.forEach { docRow(it) }
                            }
                        } else {
                            DdSectionHead("Recipes", "All recipes →", onAllRecipes)
                            recipeNotice()
                            val rows = ui.phoneRecipeRows(recipes, docRecipes, selectedRecipeId)
                            rows.forEach { anyRecipeRow(it) }
                            if (rows.isEmpty()) DdEmpty("No favorites and none made yet — see All recipes.")
                        }
                        if (hub == null || docRecipes.isNotEmpty()) DdDivider()
                        DdSectionHead("Profiles", "All profiles →", onAllProfiles)
                        visibleProfiles.take(DD_RECENT).forEach { profileRow(it) }
                        DdDivider()
                        DdSectionHead("Bean", "All beans →", onAllBeans)
                        liveBeans.take(DD_RECENT).forEach { beanRow(it) }
                        if (liveBeans.isEmpty()) DdEmpty("No beans yet — add a bag in Beans.")
                        // Grinder (#488, board PhoneBrew2): the live grinders with what
                        // each has saved for the bag, under Profile and Bean.
                        DdDivider()
                        DdSectionHead("Grinder", "Manage grinders →", onManageGrinders)
                        followControls()
                        grinderRows.forEach { row ->
                            coffee.crema.ui.components.GrinderPickerRow(row, active = row.grinder.id == activeGrinder?.id, onClick = { if (grinderGate.editable) onSelectGrinder(row.grinder.id) })
                        }
                        if (grinderRows.isEmpty()) DdEmpty("No grinders yet — add yours in Devices.")
                    } else {
                        // Grouped by type, three each, then "n more …".
                        val profiles = visibleProfiles.filter { it.name.contains(q, ignoreCase = true) || it.author.contains(q, ignoreCase = true) }
                        val matchedRecipes: List<Any> = recipes.filter {
                            it.name.contains(q, ignoreCase = true) || coffee.crema.brew.methodLabel(it.method).contains(q, ignoreCase = true)
                        } + docRecipes.filter { it.matches(q) }
                        val beanHits = coffee.crema.beans.searchBeans(ui.beans, ui.roasters, q)
                        val beans = liveBeans.filter { beanHits.matches(it.id) }.sortedByDescending { beanHits.score(it.id) }
                        val grinders = grinderRows.filter { it.grinder.name.contains(q, ignoreCase = true) }
                        val missing = mutableListOf<String>()
                        var first = true
                        fun <T> group(label: String, noun: String, plural: String, hits: List<T>, onMore: () -> Unit, row: @Composable (T) -> Unit): (@Composable () -> Unit)? {
                            if (hits.isEmpty()) { missing += plural; return null }
                            val divide = !first
                            first = false
                            return {
                                if (divide) DdDivider()
                                DdGroupHead("$label · ${hits.size}")
                                hits.take(DD_RECENT).forEach { row(it) }
                                val more = hits.size - DD_RECENT
                                if (more > 0) DdMoreLink("$more more ${if (more == 1) noun else plural} →", onMore)
                            }
                        }
                        listOfNotNull(
                            group("Recipes", "recipe", "recipes", matchedRecipes, onAllRecipes, anyRecipeRow),
                            group("Profiles", "profile", "profiles", profiles, onAllProfiles, profileRow),
                            group("Beans", "bean", "beans", beans, onAllBeans, beanRow),
                            group("Grinders", "grinder", "grinders", grinders, onManageGrinders) { row ->
                                coffee.crema.ui.components.GrinderPickerRow(row, active = row.grinder.id == activeGrinder?.id, onClick = { if (grinderGate.editable) onSelectGrinder(row.grinder.id) })
                            },
                        ).forEach { it() }
                        if (missing.isNotEmpty()) {
                            if (!first) DdDivider()
                            DdEmpty(
                                if (missing.size == 4) "Nothing matches “$q”"
                                else "No ${missing.joinToString(" or ").let { m -> if (missing.size > 2) missing.dropLast(1).joinToString(", ") + " or " + missing.last() else m }} match “$q”",
                            )
                        }
                    }
                }
            }
        }
    }
}

private const val DD_SEARCH = "Search profiles, recipes, beans, grinders"

/** The dropdown's search box, with ✕ back to the sections. */
@Composable
private fun DdSearchField(query: String, onQueryChange: (String) -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 4.dp, vertical = 4.dp)
            .height(44.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.surfaceContainerLowest)
            .border(
                1.dp,
                if (query.isNotEmpty()) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant,
                RoundedCornerShape(10.dp),
            )
            .padding(start = 12.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        PhIcon("magnifying-glass", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Box(Modifier.weight(1f)) {
            if (query.isEmpty()) {
                Text(
                    DD_SEARCH,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            androidx.compose.foundation.text.BasicTextField(
                value = query,
                onValueChange = onQueryChange,
                singleLine = true,
                textStyle = MaterialTheme.typography.bodyMedium.copy(color = MaterialTheme.colorScheme.onSurface),
                cursorBrush = androidx.compose.ui.graphics.SolidColor(MaterialTheme.colorScheme.primary),
                modifier = Modifier.fillMaxWidth().testTag("dd-search").fieldName(DD_SEARCH),
            )
        }
        if (query.isNotEmpty()) {
            IconButton(onClick = { onQueryChange("") }, modifier = Modifier.size(36.dp)) {
                PhIcon("x", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant, contentDescription = "Clear search")
            }
        }
    }
}

@Composable
private fun DdDivider() =
    HorizontalDivider(Modifier.padding(horizontal = 8.dp, vertical = 6.dp), color = MaterialTheme.colorScheme.outlineVariant)

@Composable
private fun DdEmpty(text: String) = Text(
    text,
    style = MaterialTheme.typography.bodySmall,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp),
)

@Composable
private fun DdGroupHead(label: String) =
    Box(Modifier.fillMaxWidth().padding(start = 8.dp, end = 8.dp, top = 8.dp, bottom = 6.dp)) { Eyebrow(label) }

@Composable
private fun DdMoreLink(label: String, onClick: () -> Unit) = Text(
    label,
    style = MaterialTheme.typography.labelMedium,
    color = MaterialTheme.colorScheme.primary,
    modifier = Modifier
        .padding(start = 63.dp, bottom = 4.dp)
        .clip(RoundedCornerShape(6.dp))
        .clickable(onClick = onClick)
        .padding(4.dp),
)

/** [text] with every case-insensitive [query] match bold in the primary colour. */
@Composable
private fun highlighted(text: String, query: String): androidx.compose.ui.text.AnnotatedString {
    val accent = MaterialTheme.colorScheme.primary
    return androidx.compose.ui.text.buildAnnotatedString {
        append(text)
        if (query.isEmpty()) return@buildAnnotatedString
        var from = 0
        while (true) {
            val at = text.indexOf(query, from, ignoreCase = true)
            if (at < 0) break
            addStyle(androidx.compose.ui.text.SpanStyle(fontWeight = FontWeight.SemiBold, color = accent), at, at + query.length)
            from = at + query.length
        }
    }
}

@Composable
private fun DdProfileRow(p: CremaProfile, ui: MainUiState, active: Boolean, enabled: Boolean, query: String, onClick: () -> Unit) {
    DdRow(active = active, onClick = onClick, enabled = enabled) {
        Box(
            Modifier
                .size(width = 44.dp, height = 26.dp)
                .clip(RoundedCornerShape(7.dp))
                .background(MaterialTheme.colorScheme.surfaceContainerLowest),
            contentAlignment = Alignment.Center,
        ) {
            MiniProfileSpark(profile = p, active = active, modifier = Modifier.fillMaxSize().padding(3.dp))
        }
        Column(Modifier.weight(1f)) {
            Text(
                highlighted(p.name, query),
                style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Text(
                "${formatRatio(p.dose, p.yieldOut)} · ${formatWeight(p.dose, ui.weightUnit)} · ${formatTemp(p.brewTemp, ui.tempUnit)}",
                style = TextStyle(fontFamily = JetBrainsMono, fontSize = 11.sp),
                color = if (active) LocalContentColor.current.copy(alpha = 0.8f) else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (active) PhIcon("check-circle", sizeDp = 18, tint = MaterialTheme.colorScheme.primary)
    }
}

@Composable
private fun DdRecipeRow(r: coffee.crema.core.BrewRecipe, active: Boolean, enabled: Boolean, query: String, onClick: () -> Unit) {
    val summary = remember(r) { coffee.crema.ui.BrewSelectionRules.summary(r) }
    DdRow(active = active, onClick = onClick, enabled = enabled) {
        coffee.crema.ui.recipes.RecipeIcon(null, r.method, sizeDp = 30)
        Column(Modifier.weight(1f)) {
            Text(
                highlighted(r.name, query),
                style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Text(
                listOfNotNull(
                    coffee.crema.brew.methodLabel(r.method),
                    "${summary.doseG.roundToInt()} g",
                    "${summary.waterG.roundToInt()} g",
                    summary.tempC?.let { "${it.roundToInt()} °C" },
                ).joinToString(" · "),
                style = TextStyle(fontFamily = JetBrainsMono, fontSize = 11.sp),
                color = if (active) LocalContentColor.current.copy(alpha = 0.8f) else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (active) PhIcon("check-circle", sizeDp = 18, tint = MaterialTheme.colorScheme.primary)
    }
}

/** A picker row for a recipe with no hand-brew form (#1066): its method, else its steps, under the name. */
@Composable
private fun DdDocRecipeRow(r: coffee.crema.ui.DocRecipe, active: Boolean, enabled: Boolean, query: String, onClick: () -> Unit) {
    DdRow(active = active, onClick = onClick, enabled = enabled) {
        coffee.crema.ui.recipes.RecipeIcon(r.picked, r.methodId, sizeDp = 30)
        Column(Modifier.weight(1f)) {
            Text(
                highlighted(r.name.ifBlank { "Untitled recipe" }, query),
                style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Text(
                r.pickerMeta,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
                style = TextStyle(fontFamily = JetBrainsMono, fontSize = 11.sp),
                color = if (active) LocalContentColor.current.copy(alpha = 0.8f) else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (active) PhIcon("check-circle", sizeDp = 18, tint = MaterialTheme.colorScheme.primary)
    }
}

@Composable
private fun DdBeanRow(b: coffee.crema.core.Bean, ui: MainUiState, active: Boolean, query: String, onClick: () -> Unit) {
    val roaster = ui.roasters.firstOrNull { it.id == b.roasterId }?.name
    val days = beanDaysOffRoast(b)
    DdRow(active = active, onClick = onClick) {
        RoasterMarkAvatar(name = roaster ?: b.name, sizeDp = 30, cornerDp = 8, fontSize = 13.sp)
        Column(Modifier.weight(1f)) {
            Text(
                highlighted(listOfNotNull(roaster, b.name).joinToString(" · "), query),
                style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Text(
                listOfNotNull(
                    days?.let { "${it}d off roast" },
                    b.remaining?.takeIf { (b.bagSize ?: 0f) > 0f }?.let { "${formatWeight(it, ui.weightUnit)} left" },
                ).joinToString(" · ").ifEmpty { "—" },
                style = TextStyle(fontFamily = JetBrainsMono, fontSize = 11.sp),
                color = if (active) LocalContentColor.current.copy(alpha = 0.8f) else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (active) PhIcon("check-circle", sizeDp = 18, tint = MaterialTheme.colorScheme.primary)
    }
}

@Composable
internal fun DdSectionHead(label: String, link: String, onLink: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(start = 8.dp, end = 8.dp, top = 8.dp, bottom = 6.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Eyebrow(label)
        Text(
            link,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.primary,
            modifier = Modifier.clip(RoundedCornerShape(6.dp)).clickable(onClick = onLink).padding(4.dp),
        )
    }
}

@Composable
internal fun DdRow(active: Boolean, onClick: () -> Unit, enabled: Boolean = true, content: @Composable RowScope.() -> Unit) {
    val bg = if (active) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent
    val fg = if (active) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurface
    CompositionLocalProvider(LocalContentColor provides fg) {
        Row(
            Modifier
                .fillMaxWidth()
                .alpha(if (enabled) 1f else 0.45f)
                .clip(RoundedCornerShape(12.dp))
                .background(bg)
                .clickable(enabled = enabled, onClick = onClick)
                .padding(horizontal = 8.dp, vertical = 9.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(11.dp),
            content = content,
        )
    }
}

/**
 * Tiny silhouette of a profile's segment plan (proto MiniSpark), coloured like
 * the full card preview: pressure phases solid sage, flow phases dashed blue.
 * The active row tints everything primary (the proto's active treatment).
 */
@Composable
internal fun MiniProfileSpark(profile: CremaProfile, active: Boolean, modifier: Modifier = Modifier) {
    val tel = CremaTheme.telemetry
    val primary = MaterialTheme.colorScheme.primary
    Canvas(modifier) {
        val segs = profile.segments.filter { it.time > 0f }
        if (segs.isEmpty()) return@Canvas
        val total = segs.sumOf { it.time.toDouble() }.toFloat().takeIf { it > 0f } ?: return@Canvas
        val maxV = (segs.maxOf { it.target }).coerceAtLeast(1f)
        val stroke = 2.dp.toPx()
        val dash = androidx.compose.ui.graphics.PathEffect.dashPathEffect(
            floatArrayOf(3.dp.toPx(), 2.5.dp.toPx()),
        )
        fun yOf(v: Float) = (1f - (v / maxV)) * (size.height * 0.9f) + size.height * 0.05f
        var t = 0f
        var lastY = size.height * 0.95f
        segs.forEach { s ->
            val isFlow = s.mode == Pump.Flow
            val x0 = (t / total) * size.width
            t += s.time
            val x1 = (t / total) * size.width
            val y = yOf(s.target)
            val path = Path()
            path.moveTo(x0, lastY)
            if (s.ramp == Transition.Fast) {
                path.lineTo(x0, y)
            } else {
                // Quick ease into the new level over the first ~20% of the phase.
                path.cubicTo(x0, lastY, x0, y, x0 + (x1 - x0) * 0.2f, y)
            }
            path.lineTo(x1, y)
            drawPath(
                path,
                color = when {
                    active -> primary
                    isFlow -> tel.flow
                    else -> tel.pressure
                },
                style = Stroke(
                    width = stroke,
                    cap = StrokeCap.Round,
                    join = StrokeJoin.Round,
                    pathEffect = if (isFlow) dash else null,
                ),
            )
            lastY = y
        }
    }
}

/* ────────────────────────── RUNNING (BrewRefinedA2) ─────────────────────── */

@Composable
private fun RunningBody(
    ui: MainUiState,
    live: LiveTelemetry,
    modifier: Modifier = Modifier,
    /** A recipe's steps (#856), under the timer. */
    steps: @Composable () -> Unit = {},
    /** The flow calibration chip (#674), in the FLOW chip's label row. */
    flowChip: @Composable () -> Unit = {},
    /** The earlier shot behind the graph, and its label above it. */
    behind: kotlinx.coroutines.flow.StateFlow<coffee.crema.core.BehindShot?>,
    behindLabel: @Composable () -> Unit,
) {
    val tel = CremaTheme.telemetry
    Column(modifier, verticalArrangement = Arrangement.spacedBy(9.dp)) {
        // Compact timer + yield bar. A recipe's shot that is still starting
        // has no time yet: the readout holds the last shot's.
        val totalS = (if (ui.shotInProgress) live.shotElapsedMs else 0) / 1000.0
        val mm = (totalS.toInt() / 60).toString().padStart(2, '0')
        val ss = (totalS.toInt() % 60).toString().padStart(2, '0')
        val frac = ((totalS % 1) * 10).toInt().toString()
        val eb = ui.effectiveBrew()
        val dose = eb.dose.toFloat()
        val target = eb.yieldOut.toFloat()
        // Floor at 0: lifting the cup during the post-stop drip (the shot stays
        // "in progress" until the DE1 idles) flips live weight crazy-negative —
        // keep it out of the yield readout + ratio (the bar already clamps at 525).
        val weight = (live.scaleWeightG ?: 0f).coerceAtLeast(0f)
        Surface(
            shape = RoundedCornerShape(16.dp),
            color = MaterialTheme.colorScheme.surfaceContainer,
        ) {
            Column(
                Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                Text(
                    (if (ui.shotInProgress) phaseLabel(ui.shotPhase) else "Ready").uppercase(),
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 11.sp, letterSpacing = 0.6.sp, fontWeight = FontWeight.Medium),
                    color = MaterialTheme.colorScheme.primary,
                )
                // Baseline-align the ".N" frac with the big MM:SS digits — the two
                // share one text baseline (alignByBaseline on both children is the
                // only reliable Row baseline-align in Compose), so the smaller frac
                // no longer sits low against the readout. Mirrors the tablet TimerCard.
                Row {
                    Text(
                        "$mm:$ss",
                        style = TextStyle(
                            fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium,
                            fontSize = 60.sp, lineHeight = 54.sp, letterSpacing = (-2).sp,
                            fontFeatureSettings = "tnum",
                        ),
                        modifier = Modifier.alignByBaseline(),
                    )
                    Text(
                        ".$frac",
                        style = TextStyle(
                            fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium,
                            fontSize = 28.sp, lineHeight = 54.sp, letterSpacing = (-1).sp,
                            fontFeatureSettings = "tnum",
                        ),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.alignByBaseline(),
                    )
                }
                // Yield row + bar.
                Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Eyebrow("Yield · ${formatRatio(dose, weight)}")
                        val wNow = convertWeight(weight, ui.weightUnit)
                        val wTarget = if (ui.awaitingHubValues) Measurement(UNKNOWN_VALUE, "") else convertWeight(target, ui.weightUnit)
                        Text(
                            "${wNow.value} / ${wTarget.value} ${wNow.unit}",
                            style = TextStyle(fontFamily = JetBrainsMono, fontSize = 14.sp, fontWeight = FontWeight.Medium, fontFeatureSettings = "tnum"),
                        )
                    }
                    Box(
                        Modifier.fillMaxWidth().height(8.dp).clip(RoundedCornerShape(999.dp))
                            .background(MaterialTheme.colorScheme.surfaceContainerHighest),
                    ) {
                        // Zero-guard (review #33): a zero-yield profile with no
                        // scale reading yet gives 0/0 = NaN, and
                        // fillMaxWidth(NaN) throws mid-shot. The tablet path
                        // guards this; now the phone does too.
                        val yieldFrac = if (target > 0f) (weight / target).coerceIn(0f, 1f) else 0f
                        Box(
                            Modifier.fillMaxWidth(yieldFrac).fillMaxHeight()
                                .clip(RoundedCornerShape(999.dp))
                                .background(MaterialTheme.colorScheme.primary),
                        )
                    }
                }
            }
        }

        steps()

        // 2×2 dual-channel chips — these are the chart legend.
        // Chips group by channel, as the chart's colour pairs and legend toggles
        // do: FLOW carries machine flow plus dispensed volume, WEIGHT carries
        // scale weight plus scale flow. This replaces #92's flow-beside-flow
        // pairing.
        // Unit-aware (issue 44): pressure / volume / temp / weight convert to the
        // chosen unit; flow (ml/s, g/s) and resistance are not toggled dimensions.
        val resist = live.resistanceWeight ?: live.resistance
        val cPressure = convertPressure(live.pressure, ui.pressureUnit)
        val cVolume = convertVolume(live.dispensedVolume, ui.volumeUnit)
        val cCoffee = convertTemp(live.headTemp, ui.tempUnit)
        val cWater = convertTemp(live.mixTemp, ui.tempUnit)
        // The scale's weight, or with none the flow estimate, marked as one.
        val cWeight = live.weightReadout(ui.weightUnit)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            DualChip(
                Modifier.weight(1f),
                "PRESSURE", cPressure.value, cPressure.unit, tel.pressure,
                "RESISTANCE", fmtF(resist, 2), "", tel.pressure2,
            )
            DualChip(
                Modifier.weight(1f),
                "FLOW", fmtF(live.flow), "ml/s", tel.flow,
                "VOLUME", cVolume.value, cVolume.unit, tel.flow2,
                labelExtra = flowChip,
            )
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            DualChip(
                Modifier.weight(1f),
                "COFFEE", cCoffee.value, cCoffee.unit, tel.temp,
                "WATER", cWater.value, cWater.unit, tel.temp2,
            )
            DualChip(
                Modifier.weight(1f),
                "WEIGHT", cWeight.value, cWeight.unit, tel.weight,
                "FLOW", fmtF(live.scaleFlowGPerS), "g/s", tel.weight2,
            )
        }

        // Live chart (no legend — the chips above are the legend).
        Surface(
            modifier = Modifier.weight(1f).fillMaxWidth().heightIn(min = 120.dp).testTag("running-chart"),
            shape = RoundedCornerShape(16.dp),
            color = MaterialTheme.colorScheme.surfaceContainer,
        ) {
            Column(Modifier.fillMaxSize()) {
                behindLabel()
                EnlargeableChart(Modifier.weight(1f).fillMaxWidth()) { m ->
                    val earlier by behind.collectAsStateWithLifecycle()
                    CanvasShotChart(
                        samples = live.shotTelemetry,
                        enabledChannels = ui.chartChannels,
                        modifier = m.padding(start = 2.dp, end = 8.dp, top = 8.dp, bottom = 2.dp),
                        buttonStopAtMs = live.buttonStopAtMs,
                        smoothPressure = ui.smoothPressure != false,
                        behind = earlier,
                    )
                }
            }
        }
    }
}

private fun phaseLabel(phase: String?): String = when (phase) {
    "Heating" -> "Heating"
    "Preinfusion" -> "Pre-infusion"
    "Pouring" -> "Extraction"
    "Ending" -> "Ending"
    else -> "Extraction"
}

private fun fmtF(v: Float?, digits: Int = 1): String =
    if (v == null) "—" else fmt("%.${digits}f", v)

// Dual-channel chip (proto .pf-dchip).
@Composable
private fun DualChip(
    modifier: Modifier,
    label: String, value: String, unit: String, color: Color,
    sLabel: String, sValue: String, sUnit: String, sColor: Color,
    labelExtra: @Composable () -> Unit = {},
) {
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
        modifier = modifier,
    ) {
        Column(Modifier.padding(horizontal = 12.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                Box(Modifier.size(6.dp).clip(CircleShape).background(color))
                Text(
                    label,
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.5.sp, letterSpacing = 0.7.sp, fontWeight = FontWeight.SemiBold),
                    color = color,
                )
                Spacer(Modifier.weight(1f))
                labelExtra()
            }
            Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(
                    value,
                    style = TextStyle(
                        fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium,
                        fontSize = 27.sp, lineHeight = 30.sp, letterSpacing = (-1).sp, fontFeatureSettings = "tnum",
                    ),
                    color = color,
                )
                if (unit.isNotEmpty()) Text(
                    unit,
                    style = MaterialTheme.typography.bodySmall.copy(fontSize = 11.sp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(bottom = 3.dp),
                )
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant, modifier = Modifier.padding(top = 2.dp))
            Row(
                Modifier.fillMaxWidth().padding(top = 3.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.Bottom,
            ) {
                Text(
                    sLabel,
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 8.5.sp, letterSpacing = 0.6.sp, fontWeight = FontWeight.SemiBold),
                    color = sColor,
                )
                Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        sValue,
                        style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 12.sp, fontFeatureSettings = "tnum"),
                        color = sColor,
                    )
                    if (sUnit.isNotEmpty()) Text(
                        sUnit,
                        style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

/* ────────────────────────── RESTING (BrewIdle) ──────────────────────────── */

@Composable
private fun RestingBody(
    ui: MainUiState,
    live: StateFlow<LiveTelemetry>,
    active: CremaProfile?,
    connected: Boolean,
    onOpenLastShot: (String?) -> Unit,
    onRate: (String, Int) -> Unit,
    modifier: Modifier = Modifier,
    /** Prefill Brew from a stored shot — the dial-in card's button. */
    onStartFromShot: (String) -> Unit = {},
    /** Tap-to-tare for the Scale stat tile (issue #37). */
    onTareScale: () -> Unit = {},
    /** Tares the dose scale while the tile shows it (#665). */
    onTareDose: () -> Unit = {},
    /** The weight tile's vessel chip, and its long press, the container picker (#670). */
    onChip: (ScaleRole, VesselReadout) -> Unit = { _, _ -> },
    onHold: ((ScaleRole) -> Unit)? = null,
    /** "Connect through <hub>" while another hub holds the machine. */
    onConnectThrough: (host: String, port: Int) -> Unit = { _, _ -> },
    /** A stored shot whole (#310 P4a): the last-shot card's curve. */
    loadShot: suspend (String) -> coffee.crema.history.StoredShot? = { null },
    /** A history row by id, from the store (#310 A3b); read with `ui.history.version` as a key. */
    historyRow: (String) -> coffee.crema.history.ShotRow? = { null },
    /** A bag's newest machine shot, from the store (#310 A3b). */
    lastMachineShotOf: (String) -> coffee.crema.history.ShotRow? = { null },
    /** The status card under the tiles, or null. */
    status: BrewStatus? = null,
    onOpenMaintenance: () -> Unit = {},
    onDismissStatus: () -> Unit = {},
    onOpenFlowCalibration: () -> Unit = {},
    onConnectScale: () -> Unit = {},
    /** A remote's "Tell me when ready" (#671). */
    onRequestReady: () -> Unit = {},
    /** This cup's ready-card lines (#662). */
    cupLines: @Composable () -> Unit = {},
) {
    val tel = CremaTheme.telemetry
    Column(modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        // ── Ready hero ───────────────────────────────────────────────────────
        ReadyHero(ui, live, connected, wakeWith = "Coffee", onRequestReady = onRequestReady, onConnectThrough = onConnectThrough) {
            val (dose, yieldOut, brewTemp) = ui.effectiveBrew()
            ReadyShot(ui, active, dose, yieldOut, brewTemp.toFloat(), ui.effectivePreinf())
        }

        cupLines()

        // ── Last shot — full result card (sits below the active-profile card) ─
        // Visibility matches the tablet/web: the *session's* completed shot — set on
        // ShotCompleted, held until the next shot overwrites it, hidden while a shot
        // runs (RestingBody isn't shown then), and gone on relaunch. The matching
        // stored shot carries the recorded samples (curve) + the editable rating.
        val last = ui.lastShot
        if (last != null) {
            LastShotCard(ui, last, loadShot, historyRow, onOpenLastShot, onRate)
        } else {
            // Dial-in card — the active bag's last STORED shot + its "next
            // time" plan (bean-workflow-unify §A2). Only when no session
            // Last-shot card is up, so the same shot is never shown twice.
            val lastBeanShot = ui.activeBeanId?.let { bid ->
                // Machine shots only (issue #10) — a logged pourover on the
                // same bag must not seed the DE1 dial-in card.
                remember(ui.history.version, bid) { lastMachineShotOf(bid) }
            }
            if (lastBeanShot != null) {
                PhoneDialInCard(
                    shot = lastBeanShot,
                    weightUnit = ui.weightUnit,
                    onStart = { onStartFromShot(lastBeanShot.id) },
                    onOpen = { onOpenLastShot(lastBeanShot.id) },
                )
            }
        }

        LiveReadouts(live) { latest ->
            MachineTiles(ui, latest, connected, onTareScale = onTareScale, onTareDose = onTareDose, onChip = onChip, onHold = onHold)
        }
        status?.let {
            BrewStatusCard(it, onOpenMaintenance = onOpenMaintenance, onDismiss = onDismissStatus, onOpenFlowCalibration = onOpenFlowCalibration, onConnectScale = onConnectScale)
        }
    }
}

/** The session's last shot: its curve, its numbers and its rating. Opens it in History. */
@Composable
internal fun LastShotCard(
    ui: MainUiState,
    last: coffee.crema.ui.LastShot,
    loadShot: suspend (String) -> coffee.crema.history.StoredShot?,
    historyRow: (String) -> coffee.crema.history.ShotRow?,
    onOpenLastShot: (String?) -> Unit,
    onRate: (String, Int) -> Unit,
) {
    val stored = remember(ui.history.version, last.id) { last.id?.let(historyRow) }
    // The curve loads with the shot (#310 P4a): the row holds none.
    val storedCurve by androidx.compose.runtime.produceState<List<coffee.crema.ui.TelemetrySample>>(emptyList(), stored?.id, stored?.summary) {
        value = stored?.id?.let { loadShot(it) }?.samples.orEmpty()
    }
    Surface(
        onClick = { onOpenLastShot(last.id) },
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 12.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            val ago = remember(last.completedAtMs) {
                last.completedAtMs.takeIf { it > 0L }?.let {
                    coffee.crema.ui.relativeAgo(it)
                }
            }
            // Header — "Last shot · N ago" over the profile · bean (when known);
            // chevron hints the tap-through to History.
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Eyebrow(if (ago != null) "Last shot · $ago" else "Last shot")
                    val ctx = stored?.let { listOfNotNull(it.profileName, it.beanLabel).joinToString(" · ") }
                        ?.takeIf { it.isNotBlank() }
                    if (ctx != null) Text(
                        ctx,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
                PhIcon("caret-right", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            // Actual extraction curve — recorded samples, mirroring the plan
            // curve in the Ready hero above (live = false: full shot, no cursor).
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(96.dp)
                    .clip(MaterialTheme.shapes.medium)
                    .background(MaterialTheme.colorScheme.surfaceContainerLowest),
            ) {
                val samples = storedCurve
                if (samples.isNotEmpty()) {
                    EnlargeableChart(Modifier.fillMaxSize()) { m ->
                        CanvasShotChart(
                            samples = samples,
                            enabledChannels = ui.chartChannels,
                            live = false,
                            modifier = m.padding(start = 2.dp, end = 8.dp, top = 8.dp, bottom = 2.dp),
                        )
                    }
                } else {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        Text(
                            "No curve recorded for this shot.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
            // Outcome — Time · Yield · Ratio · Peak (same stat treatment as the hero strip).
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                val y = convertWeight(last.yieldG, ui.weightUnit)
                val ratio = run {
                    val yy = last.yieldG
                    val d = stored?.doseG
                    if (yy != null && d != null && d > 0f) formatRatio(d, yy) else "—"
                }
                val peak = convertPressure(last.peakPressure, ui.pressureUnit)
                ReadyParam("TIME", fmt("%.1f", last.durationMs / 1000.0), "s", Modifier.weight(1f))
                ReadyParam("YIELD", if (last.yieldG != null) y.value else "—", if (last.yieldG != null) y.unit else "", Modifier.weight(1f))
                ReadyParam("RATIO", ratio, "", Modifier.weight(1f))
                ReadyParam("PEAK", if (last.peakPressure != null) peak.value else "—", if (last.peakPressure != null) peak.unit else "", Modifier.weight(1f))
                // What ended the shot — moved here from the fired
                // highlights on the hero timer / dual chips (user
                // direction). Icon only — the SAME icon the condition
                // wears on the stop surfaces; a dash when unclassified.
                val si = stopIcon(ui.lastStopReason)
                ReadyParam("STOPPED", stopText(ui.lastStopReason), "", Modifier.weight(1f), icon = si)
            }
            // Tappable stars — inline quick-rate; persists to the stored shot. Its
            // own clickable, so a star tap doesn't also open History.
            if (stored != null) {
                CremaStarRating(
                    stored.rating ?: 0,
                    onChange = { r -> onRate(stored.id, r) },
                    starDp = 18,
                    emptyTint = MaterialTheme.colorScheme.outline,
                )
            }
        }
    }
}

/**
 * Brew's ready card: whether the DE1 is, its group temperature and warm-up,
 * then [content], what would run. [wakeWith]: the button that wakes it.
 */
@Composable
internal fun ReadyHero(
    ui: MainUiState,
    live: StateFlow<LiveTelemetry>,
    connected: Boolean,
    wakeWith: String,
    onRequestReady: () -> Unit,
    onConnectThrough: (host: String, port: Int) -> Unit,
    content: @Composable () -> Unit,
) {
    val tel = CremaTheme.telemetry
    Surface(shape = RoundedCornerShape(16.dp), color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(
            Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 14.dp, bottom = 12.dp),
            verticalArrangement = Arrangement.spacedBy(11.dp),
        ) {
            // Badge + group temp. "Ready" needs a state the DE1 actually
            // reported — a link with none yet is syncing (BrewReadiness).
            val notReady = machineNotReady(ui.machineSubstate)
            val readiness = brewReadiness(connected, ui.machineStateName, ui.machineSubstate, notReady)
            // #671: the time to ready (the hub's on a remote), in the core's words.
            val ttr = ui.timeToReady?.takeIf { connected }
            val (badge, badgeColor) = when (readiness) {
                BrewReadiness.NOT_CONNECTED -> "Not connected" to MaterialTheme.colorScheme.onSurfaceVariant
                BrewReadiness.SYNCING -> "Syncing with the DE1…" to MaterialTheme.colorScheme.onSurfaceVariant
                BrewReadiness.ASLEEP -> (if (ui.wakePending) "Waking…" else if (wakeWith == "Coffee") "Asleep — tap Coffee to wake" else "Asleep — tap $wakeWith") to MaterialTheme.colorScheme.onSurfaceVariant
                BrewReadiness.HEATING -> "" to HeatingAmber // counts down below
                BrewReadiness.NOT_READY -> notReady.orEmpty() to HeatingAmber
                BrewReadiness.READY -> "Ready to brew" to tel.success
            }
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                // The group reading keeps its line; the hub's name gives way.
                Row(
                    Modifier.weight(1f).padding(end = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(7.dp),
                ) {
                    Box(Modifier.size(8.dp).clip(CircleShape).background(badgeColor))
                    val badgeStyle = MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.SemiBold, fontSize = 13.sp)
                    if (readiness == BrewReadiness.HEATING) {
                        PhoneHeatingBadge(ttr, ui.timeToReadyFromWallMs, badgeStyle)
                    } else {
                        Text(badge, style = badgeStyle, color = badgeColor)
                    }
                    // Authority cue: this device is a remote; its config +
                    // controls are the hub's (single-owner config / control).
                    ui.remoteBrewCue(connected)?.let { cue ->
                        Text(
                            cue,
                            style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.Medium, fontSize = 11.5.sp),
                            color = MaterialTheme.colorScheme.primary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                    }
                }
                LiveReadouts(live) { latest ->
                    Text(
                        latest.headTemp?.let { "Group ${formatTemp(it, ui.tempUnit)}" } ?: "Group —",
                        style = TextStyle(fontFamily = JetBrainsMono, fontSize = 12.sp, fontFeatureSettings = "tnum"),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        softWrap = false,
                    )
                }
            }
            // #671: the warm-up bar, "Warmed up in 0:33", and on a remote
            // "Tell me when ready".
            PhoneTtrExtras(
                ttr = ttr,
                heating = readiness == BrewReadiness.HEATING,
                remote = ui.offersReadyNotify,
                requested = ui.readyNotifyRequested,
                onRequestReady = onRequestReady,
                tempUnit = ui.tempUnit,
            )
            // Another hub holds the machine: say how to get it here.
            if (!connected) HubHoldsMachineNotice(ui, onConnectThrough = onConnectThrough)
            content()
        }
    }
}

/** What the shot would be: its targets, [profile]'s plan curve, and its key numbers. */
@Composable
internal fun ReadyShot(
    ui: MainUiState, profile: CremaProfile?, dose: Double, yieldOut: Double, brewTemp: Float, preinfS: Double,
    /** A recipe's own line in the targets' place, while its shot can change (X91). */
    line: (@Composable () -> Unit)? = null,
) {
    if (line != null) line() else ReadyTargets(ui, dose, yieldOut)
    // Plan curve — the full target profile, dimmed.
    Box(
        Modifier
            .fillMaxWidth()
            .height(108.dp)
            .clip(MaterialTheme.shapes.medium)
            .background(MaterialTheme.colorScheme.surfaceContainerLowest),
    ) {
        if (profile != null && profile.segments.isNotEmpty()) {
            CanvasProfilePreview(segments = profile.segments, modifier = Modifier.fillMaxSize().alpha(0.75f))
        } else {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text(
                    "No profile loaded — pick one above.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
    // 4-up param strip.
    val peakBar = profile?.segments?.filter { it.mode != Pump.Flow }?.maxOfOrNull { it.target }
    val estTime = remember(profile) { profile?.let { estimatedShotSeconds(it) } }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        val readyTemp = convertTemp(brewTemp, ui.tempUnit)
        val readyPress = convertPressure(peakBar?.toFloat(), ui.pressureUnit)
        ReadyParam("TEMP", if (ui.awaitingHubValues) UNKNOWN_VALUE else readyTemp.value, if (ui.awaitingHubValues) "" else readyTemp.unit, Modifier.weight(1f))
        val readyPreinf = Math.round(preinfS)
        ReadyParam("PRE-INF", "$readyPreinf", "s", Modifier.weight(1f))
        ReadyParam("PRESSURE", if (peakBar != null) readyPress.value else "—", if (peakBar != null) readyPress.unit else "", Modifier.weight(1f))
        ReadyParam("EST. TIME", estTime?.let { "~$it" } ?: "—", if (estTime != null) "s" else "", Modifier.weight(1f))
    }
}

/** Dose → yield, and their ratio. */
@Composable
private fun ReadyTargets(ui: MainUiState, dose: Double, yieldOut: Double) {
    Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        // A remote before the hub's first snapshot shows "—".
        val known = !ui.awaitingHubValues
        TargetNumber(dose, ui.weightUnit, known)
        PhIcon(
            "arrow-right", sizeDp = 18,
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(bottom = 8.dp),
        )
        TargetNumber(yieldOut, ui.weightUnit, known)
        Spacer(Modifier.weight(1f))
        Text(
            if (known) formatRatio(dose, yieldOut) else UNKNOWN_VALUE,
            style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 20.sp, fontFeatureSettings = "tnum"),
            color = MaterialTheme.colorScheme.primary,
            modifier = Modifier.padding(bottom = 6.dp),
        )
    }
}

/**
 * The machine at a glance: group, steam, tank, and the one weight tile (#665,
 * Option A): the dose scale until the shot, the cup's result after it; today's
 * Scale tile with one scale. A recipe's tiles only show ([onTareScale] and the
 * rest left out); without [machine], a recipe made by hand, only the scale's.
 */
@Composable
internal fun MachineTiles(
    ui: MainUiState,
    latest: LiveTelemetry,
    connected: Boolean,
    machine: Boolean = true,
    /** A recipe's own scale, whichever Brew would show. */
    recipeScale: ScaleRole? = null,
    /** The shot's group temperature: the Group tile is green from there. */
    brewTemp: Float? = ui.activeProfile()?.brewTemp,
    onTareScale: (() -> Unit)? = null,
    onTareDose: (() -> Unit)? = null,
    onChip: ((ScaleRole, VesselReadout) -> Unit)? = null,
    onHold: ((ScaleRole) -> Unit)? = null,
) {
    val scaleConnected = ui.scaleState == ScaleBleManager.State.READY
    val cupVessel = rememberVessel(ui, latest, ScaleRole.Cup, readOnly = recipeScale != null)
    val doseVessel = rememberVessel(ui, latest, ScaleRole.Dose, readOnly = recipeScale != null)
    val chip = when (recipeScale) {
        ScaleRole.Dose -> coffee.crema.ui.WeightChip(coffee.crema.ui.ChipScale.DOSE, "Dose scale", ui.doseReadingG(latest).takeIf { ui.doseScaleUp }, null, null)
        ScaleRole.Cup -> coffee.crema.ui.WeightChip(coffee.crema.ui.ChipScale.CUP, "Weight", latest.scaleWeightG, null, null)
        null -> coffee.crema.ui.weightChip(
            ui.weightChipInput(latest, yieldG = ui.resolvedCup?.yieldG?.value, noTare = doseVessel?.doseLine != null),
        )
    }
    Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        val groupOk = connected && latest.headTemp != null &&
            brewTemp != null && latest.headTemp >= brewTemp - 2f
        // Ready tints derived (was hardcoded false): steam boiler up to temp,
        // tank above the low-water mark. Mirrors the Group tile's pattern.
        // Target-relative, not the hardcoded 130 °C this used to be: an
        // absolute threshold never lit for a 120 °C steam target and lit
        // 30 °C early for a 160 °C one. One rule, shared with the chips
        // and the other shells (core `steam_at_temperature`).
        val steamOk = connected && steamAtTemperature(latest.steamTemp, rememberModeTargets(ui).steamTempC)
        val tankOk = connected && latest.waterLevelMm != null && !ui.refillSoon(latest)
        // Compact, unit-aware status (issue 44): converted value + explicit
        // glyph, no space — this dense 4-up strip can't fit "148.0 °C".
        val groupM = convertTemp(latest.headTemp, ui.tempUnit)
        val steamM = convertTemp(latest.steamTemp, ui.tempUnit)
        // After a shot, lifting the cup flips the scale crazy-negative (cup mass
        // removed from the tared baseline). On this resting tile show the last
        // shot's yield instead of a nonsense negative — web/tablet parity (they
        // freeze the brew weight to the final post-shot rather than tracking live).
        val liveScaleG = latest.scaleWeightG ?: 0f
        val restScaleG = if (liveScaleG < 0f) (ui.lastShot?.yieldG ?: 0f) else liveScaleG
        val scaleM = convertWeight(restScaleG, ui.weightUnit)
        if (machine) MStat("Group", "thermometer", latest.headTemp?.let { "${groupM.value}${groupM.unit}" } ?: "—", groupOk, Modifier.weight(1f).fillMaxHeight())
        if (machine) MStat("Steam", "cloud", latest.steamTemp?.let { "${steamM.value}${steamM.unit}" } ?: "—", steamOk, Modifier.weight(1f).fillMaxHeight())
        val tankM = formatTankLevel(latest.waterLevelMm, ui.waterLevelUnit, ui.volumeUnit)
        if (machine) MStat("Tank", "drop-half", if (latest.waterLevelMm != null) "${tankM.value}${tankM.unit}" else "—", tankOk, Modifier.weight(1f).fillMaxHeight())
        if (chip.scale == coffee.crema.ui.ChipScale.DOSE) {
            // The dose scale: tapping tares it.
            val doseM = convertWeight(chip.valueG?.coerceAtLeast(0f) ?: 0f, ui.weightUnit)
                .let { m -> doseVessel?.takeIf { it.progress != null }?.let { m.copy(value = it.number) } ?: m }
            MStat(
                chip.label, "scales", "${doseM.value}${doseM.unit}", chip.weighed,
                Modifier.weight(1f).fillMaxHeight(),
                onTap = onTareDose,
                sub = chip.phoneSub,
                onHold = onHold?.takeIf { ui.scaleUp(ScaleRole.Dose) }?.let { hold -> { hold(ScaleRole.Dose) } },
                chip = doseVessel?.let { v -> { VesselChip(v, onChip?.takeIf { ui.picksVessels }?.let { on -> { on(ScaleRole.Dose, v) } }, small = true) } },
            )
        } else {
            // Tap-to-tare (issue #37): while connected, tapping the Scale tile
            // tares; during a shot nothing is sent, and the tap says why.
            MStat(
                if (chip.label == "Weight") "Scale" else chip.label, "scales",
                if (scaleConnected) "${ui.tileVessel(cupVessel)?.number ?: scaleM.value}${scaleM.unit}" else "—", scaleConnected,
                Modifier.weight(1f).fillMaxHeight(),
                onTap = onTareScale.takeIf { scaleConnected },
                sub = chip.phoneSub,
                onHold = onHold?.takeIf { scaleConnected }?.let { hold -> { hold(ScaleRole.Cup) } },
                chip = cupVessel?.let { v -> { VesselChip(v, onChip?.takeIf { ui.picksVessels }?.let { on -> { on(ScaleRole.Cup, v) } }, small = true) } },
            )
        }
    }
}

@Composable
private fun TargetNumber(value: Double, weightUnit: String, known: Boolean = true) {
    val w = if (known) convertWeight(value.toFloat(), weightUnit) else Measurement(UNKNOWN_VALUE, "")
    Row(verticalAlignment = Alignment.Bottom) {
        Text(
            w.value,
            style = TextStyle(
                fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium,
                fontSize = 40.sp, lineHeight = 40.sp, letterSpacing = (-1.5).sp, fontFeatureSettings = "tnum",
            ),
        )
        Text(
            w.unit,
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 1.dp, bottom = 5.dp),
        )
    }
}

/** Writes default values too: a 36 g yield is the model's default, and the core needs it. */
private val shotTimeJson = Json { encodeDefaults = true; explicitNulls = false }

/** The Ready card's EST. TIME stat, seconds, from the core
 *  (`estimated_shot_seconds`); null when the profile's step times don't say. */
internal fun estimatedShotSeconds(profile: CremaProfile): Int? = runCatching {
    coreJson.decodeFromString<Int?>(estimatedShotSecondsJson(shotTimeJson.encodeToString(CremaProfile.serializer(), profile)))
}.getOrNull()

@Composable
private fun ReadyParam(
    label: String,
    value: String,
    unit: String,
    modifier: Modifier = Modifier,
    /** Optional leading icon before the value (the Stopped attribution). */
    icon: String? = null,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        val labelText: @Composable () -> Unit = {
            Text(
                label,
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 8.5.sp, letterSpacing = 0.6.sp, fontWeight = FontWeight.SemiBold),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (icon != null) {
            // Icon-only stat (STOPPED): centre the lone glyph under its
            // label — wrap-content inner column, so the label keeps the
            // shared left edge. Value-sized (15 dp ≈ the 15 sp numerals).
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(2.dp)) {
                labelText()
                PhIcon(icon, sizeDp = 15, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            return@Column
        }
        labelText()
        // The shared value+unit treatment (tablet LastShotStat / web
        // `.ls-v em`): baseline-aligned, faint, 3 dp gap — this row used to
        // hand-roll it with a box-bottom align + 1 dp gap + full-strength
        // unit colour, which read squished and heavy next to the other shells.
        CremaValueUnit(value, unit.takeIf { it.isNotEmpty() }, valueSize = 15.sp, unitSize = 10.sp)
    }
}

/**
 * Phone-native dial-in card (bean-workflow-unify §A2) — the active bag's last
 * STORED shot + its "next time" plan, in the SAME card language as the session
 * Last-shot card above it (Surface 16dp / surfaceContainer, eyebrow + context
 * line + caret header, [ReadyParam] stat cells). The scrollable ready column
 * has no height budget, so unlike the tablet's slot-measured card the plan
 * gets room to breathe (4 lines) and the apply is a full-width tonal button.
 * The shared `ui/components/DialInCard` stays the tablet rendering.
 */
@Composable
private fun PhoneDialInCard(
    shot: coffee.crema.history.ShotMeta,
    weightUnit: String,
    /** Re-apply this shot's setup (profile + bag + grind + targets). */
    onStart: () -> Unit,
    /** Open this shot in History. */
    onOpen: () -> Unit,
) {
    val minute = coffee.crema.ui.rememberMinuteBucket()
    val ago = shot.completedAtMs.takeIf { it > 0L }?.let { coffee.crema.ui.relativeAgo(it, minute) }
    val yieldM = convertWeight(shot.yieldG, weightUnit)
    val ratio = formatRatio(shot.doseG, shot.yieldG)
    val plan = shot.nextPlan?.trim()?.takeIf { it.isNotEmpty() }
    Surface(
        onClick = onOpen,
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 12.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            // Header — eyebrow + the profile the apply will load; rating and
            // the tap-through caret on the right (Last-shot card parity).
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Eyebrow(if (ago != null) "Where you left off · $ago" else "Where you left off")
                    shot.profileName?.let {
                        Text(
                            it,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                if ((shot.rating ?: 0) > 0) {
                    CremaStarRating(
                        shot.rating ?: 0,
                        starDp = 11,
                        emptyTint = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.25f),
                    )
                }
                PhIcon("caret-right", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            // What that shot actually was — same stat cells as the hero strip.
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                ReadyParam("GRIND", shot.effectiveGrindSetting ?: "—", "", Modifier.weight(1f))
                ReadyParam("YIELD", if (shot.yieldG != null) yieldM.value else "—", if (shot.yieldG != null) yieldM.unit else "", Modifier.weight(1f))
                ReadyParam("RATIO", ratio, "", Modifier.weight(1f))
                ReadyParam("TIME", fmt("%.0f", shot.durationMs / 1000.0), "s", Modifier.weight(1f))
            }
            // The plan — the card's reason to exist: accent bar + italic quote.
            if (plan != null) {
                Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min)) {
                    Spacer(
                        Modifier.width(2.dp).fillMaxHeight()
                            .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.6f)),
                    )
                    Text(
                        plan,
                        style = MaterialTheme.typography.bodySmall.copy(fontStyle = androidx.compose.ui.text.font.FontStyle.Italic),
                        color = MaterialTheme.colorScheme.onSurface,
                        maxLines = 4,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(start = 8.dp),
                    )
                }
            }
            // Compact end-aligned action pill (shared with the tablet card) —
            // the old full-width tonal button overweighted a card whose whole
            // surface is already the tap-through.
            DialInApplyChip(onClick = onStart, modifier = Modifier.align(Alignment.End))
        }
    }
}

// Machine-readiness tile (proto .pf-mstat-i) — a labelled live machine stat
// (NOT a chart channel): group temp / steam temp / tank level / scale weight.
@Composable
private fun MStat(
    label: String,
    icon: String,
    value: String,
    ok: Boolean,
    modifier: Modifier = Modifier,
    /** Non-null = the tile is tappable (Scale tile → tare, issue #37). */
    onTap: (() -> Unit)? = null,
    /** A short line under the value (the weight tile's "weighing…", #665). */
    sub: String? = null,
    /** A long press on a tappable tile (the container picker, #670). */
    onHold: (() -> Unit)? = null,
    /** The vessel on the scale (#670): its chip takes [sub]'s place. */
    chip: (@Composable () -> Unit)? = null,
) {
    val tel = CremaTheme.telemetry
    val m = if (onTap != null) modifier.clip(RoundedCornerShape(11.dp)).combinedClickable(
        onLongClickLabel = if (onHold != null) "Which container?" else null,
        onLongClick = onHold,
        onClick = onTap,
    ) else modifier
    Surface(shape = RoundedCornerShape(11.dp), color = MaterialTheme.colorScheme.surfaceContainer, modifier = m) {
        Column(
            Modifier.padding(vertical = 8.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(3.dp),
        ) {
            Text(
                label.uppercase(),
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 8.5.sp, letterSpacing = 0.6.sp, fontWeight = FontWeight.SemiBold),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                PhIcon(icon, sizeDp = 15, tint = if (ok) tel.success else MaterialTheme.colorScheme.onSurfaceVariant)
                Spacer(Modifier.width(5.dp))
                Text(
                    value,
                    style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 12.5.sp, fontFeatureSettings = "tnum"),
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                )
            }
            if (chip != null) {
                Box(Modifier.padding(horizontal = 4.dp)) { chip() }
            } else if (sub != null) {
                Text(
                    sub,
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                    modifier = Modifier.padding(horizontal = 4.dp),
                )
            }
        }
    }
}

/* ────────────────────────── Foot ────────────────────────────────────────── */

@Composable
private fun ModeCluster(
    // Narrow, stable params (review #43d / deferred #37): the whole-MainUiState
    // param made the pills re-execute on every telemetry tick; with only the
    // mode fields, Compose skips the cluster unless one of these changed.
    machineStateName: MachineState?,
    modeElapsedMs: Long,
    targets: ModeTargets,
    /** The core's resolved hot-water target: the chip's amount or time. */
    hotWaterTarget: coffee.crema.core.HotWaterTarget?,
    volumeUnit: String,
    /** False on a remote before the hub's first snapshot ("—" subs). */
    targetsKnown: Boolean,
    tempUnit: String,
    connected: Boolean,
    pressGuard: PressGuard,
    /** Steam, Water and Flush: true when the pill showed its run's Stop at the touch (X60). */
    onSteam: (Boolean) -> Unit,
    onWater: (Boolean) -> Unit,
    onFlush: (Boolean) -> Unit,
    /** Live steam-boiler reading + wire substate — drive the pill glyphs. */
    steamTemp: Float?,
    machineSubstate: String?,
    modifier: Modifier = Modifier,
    /** The Steam pill's line while a milk probe is in charge (#857). */
    steamProbeSub: String? = null,
    /** The hot water now running: the Water pill's line. */
    water: WaterPourText? = null,
) {
    val tel = CremaTheme.telemetry
    // Live pill subs (were hardcoded): resting = the *target* the firmware
    // will hold (machine ShotSettings → QC → legacy default), active = an
    // `elapsed / total s` counter from the VM mode clock (web chip-sub parity).
    val steaming = machineStateName == MachineState.Steam
    val dispensing = machineStateName == MachineState.HotWater
    val flushing = machineStateName == MachineState.HotWaterRinse
    fun deg(c: Float) = fmt("%.0f°", if (tempUnit == "F") celsiusToFahrenheit(c) else c)
    // Steam has its own boiler; Water and Flush come off the group, so they
    // share the group signal (as does the Coffee button).
    val steamHot = steamAtTemperature(steamTemp, targets.steamTempC)
    val groupHot = groupAtTemperature(machineSubstate)
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        ModePill(
            "Steam",
            steamProbeSub ?: if (steaming) modeRunningSub(modeElapsedMs, targets.steamTimeoutS)
            else if (!targetsKnown) UNKNOWN_VALUE
            else "${deg(targets.steamTempC)} · ${targets.steamTimeoutS.toInt()}s",
            "cloud", tel.modeSteam,
            active = steaming,
            enabled = connected, atTemperature = steamHot, onTap = onSteam, guard = pressGuard, tag = "brew-steam", modifier = Modifier.weight(1f),
        )
        ModePill(
            "Water",
            if (dispensing) water?.short ?: modeRunningSub(modeElapsedMs, targets.hotWaterTimeoutS)
            else if (!targetsKnown) UNKNOWN_VALUE
            else hotWaterTarget?.let { "${hotWaterCompactAmount(it)} · ${deg(targets.hotWaterTempC)}" } ?: deg(targets.hotWaterTempC),
            "drop", tel.modeWater,
            active = dispensing,
            enabled = connected, atTemperature = groupHot, onTap = onWater, guard = pressGuard, tag = "brew-water", modifier = Modifier.weight(1f),
        )
        ModePill(
            "Flush",
            if (flushing) modeRunningSub(modeElapsedMs, targets.flushTimeS)
            else if (!targetsKnown) UNKNOWN_VALUE
            else "${targets.flushTimeS.toInt()}s purge",
            "sparkle", tel.modeFlush,
            active = flushing,
            enabled = connected, atTemperature = groupHot, onTap = onFlush, guard = pressGuard, tag = "brew-flush", modifier = Modifier.weight(1f),
        )
    }
}

/**
 * Active service-mode banner — the phone's steaming / hot-water / flushing
 * feedback (web `ModeHeadStatus` parity): mode label, live `elapsed / total s`
 * with the measured temperature, a progress bar against the firmware timeout,
 * and a Stop that requests Idle (same as tapping the active pill).
 */
@Composable
private fun ModeStatusBanner(
    label: String,
    elapsedMs: Long,
    targetS: Float,
    tempLabel: String?,
    color: Color,
    onStop: () -> Unit,
    /** Hot water: how much is in has its own line, with the time where the temperature was. */
    water: WaterPourText? = null,
) {
    val elapsedS = elapsedMs / 1000f
    val meta = if (water != null) water.time.orEmpty() else fmt("%.1f / %.0f s", elapsedS, targetS) +
        (tempLabel?.let { " · $it" } ?: "")
    val fraction = if (water != null) water.fraction else if (targetS > 0f) (elapsedS / targetS).coerceIn(0f, 1f) else 0f
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = color.copy(alpha = 0.16f).blendOverSurface(MaterialTheme.colorScheme.surfaceContainer),
    ) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(8.dp).clip(CircleShape).background(color))
                Spacer(Modifier.width(8.dp))
                Text(
                    label,
                    style = MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.SemiBold),
                    color = MaterialTheme.colorScheme.onSurface,
                )
                Spacer(Modifier.weight(1f))
                Text(
                    meta,
                    style = TextStyle(fontFamily = JetBrainsMono, fontSize = 13.sp, fontWeight = FontWeight.Medium, fontFeatureSettings = "tnum"),
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                )
                Spacer(Modifier.width(10.dp))
                Surface(
                    onClick = onStop,
                    shape = RoundedCornerShape(999.dp),
                    color = MaterialTheme.colorScheme.surfaceContainerHighest,
                ) {
                    Text(
                        "Stop",
                        Modifier.padding(horizontal = 12.dp, vertical = 5.dp),
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                }
            }
            water?.let { coffee.crema.ui.brewlog.Figure(coffee.crema.ui.brewlog.LeadFigure(it.number, it.unit, it.of, it.about), tag = "water-amount") }
            if (fraction != null) Box(
                Modifier.fillMaxWidth().height(5.dp).clip(RoundedCornerShape(999.dp))
                    .background(MaterialTheme.colorScheme.surfaceContainerHighest),
            ) {
                Box(
                    Modifier
                        .fillMaxWidth(fraction)
                        .fillMaxHeight()
                        .clip(RoundedCornerShape(999.dp))
                        .background(color),
                )
            }
            water?.let { coffee.crema.ui.components.WaterPourLines(it) }
        }
    }
}

@Composable
private fun ModePill(
    label: String, sub: String, icon: String, color: Color,
    active: Boolean, enabled: Boolean,
    /** Heater up to temperature — dims the GLYPH only. `enabled` already
     *  greys the whole pill for "not pressable"; a cold heater IS pressable. */
    atTemperature: Boolean,
    /** True when the pill showed its run's Stop (`active`) at the touch (X60). */
    onTap: (Boolean) -> Unit,
    /** Its start takes no press meant for a sheet that just closed; its Stop always goes. */
    guard: PressGuard, tag: String, modifier: Modifier = Modifier,
) {
    val shown = rememberPressShown(active)
    val bg = color.copy(alpha = 0.16f).blendOverSurface(MaterialTheme.colorScheme.surfaceContainer)
    Surface(
        onClick = { shown.take().let { if (it || guard.takesUncovered(tag)) onTap(it) } },
        enabled = enabled,
        shape = RoundedCornerShape(12.dp),
        color = bg,
        border = if (active) androidx.compose.foundation.BorderStroke(1.5.dp, color) else null,
        modifier = modifier.testTag(tag).alpha(if (enabled) 1f else 0.55f).pressOf(guard, tag, PressGuard.Control(active, starts = !active)).recordPressShown(shown),
    ) {
        Column(
            Modifier.padding(vertical = 9.dp, horizontal = 4.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(3.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                PhIcon(icon, sizeDp = 17, tint = if (atTemperature) color else MaterialTheme.colorScheme.onSurfaceVariant)
                Text(
                    label,
                    style = MaterialTheme.typography.labelLarge.copy(fontSize = 13.sp, fontWeight = FontWeight.SemiBold),
                    color = MaterialTheme.colorScheme.onSurface,
                )
            }
            Text(
                sub,
                style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 10.sp, fontFeatureSettings = "tnum"),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
            )
        }
    }
}

@Composable
private fun CoffeeCta(shows: CoffeeButton, wakeLabel: String, uploading: Boolean, enabled: Boolean, onTap: (CoffeeButton) -> Unit, guard: PressGuard) {
    val running = shows == CoffeeButton.Stop
    val shown = rememberPressShown(shows)
    // In a recipe's button's place, a start takes a new press (a remote whose hub's run just ended).
    guard.Shows(BIG_BUTTON, shows, PressGuard.Kind.Other)
    val tap = { shown.take().let { if (it == CoffeeButton.Stop || guard.takes(BIG_BUTTON, PressGuard.Control(it, starts = it == CoffeeButton.Coffee))) onTap(it) } }
    val bg = if (running) StopContainer else MaterialTheme.colorScheme.primary
    val fg = if (running) StopContent else MaterialTheme.colorScheme.onPrimary
    val clickable = enabled && (shows != CoffeeButton.Coffee || !uploading)
    val label = when { running -> "Stop"; shows == CoffeeButton.Wake -> wakeLabel; uploading -> "Uploading…"; else -> "Coffee" }
    val icon = when { running -> "stop"; shows == CoffeeButton.Wake -> "sun"; uploading -> "arrows-clockwise"; else -> "coffee" }
    Surface(
        onClick = tap,
        enabled = clickable,
        shape = RoundedCornerShape(999.dp),
        color = if (clickable || running) bg else bg.copy(alpha = 0.4f),
        modifier = Modifier.fillMaxWidth().height(58.dp).testTag("brew-coffee").pressOf(guard, BIG_BUTTON, PressGuard.Control(shows, starts = shows == CoffeeButton.Coffee)).recordPressShown(shown),
    ) {
        Row(
            Modifier.fillMaxSize(),
            horizontalArrangement = Arrangement.Center,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            PhIcon(icon, sizeDp = 22, tint = fg)
            Spacer(Modifier.width(10.dp))
            Text(
                label,
                style = MaterialTheme.typography.titleMedium.copy(fontSize = 17.sp, fontWeight = FontWeight.SemiBold),
                color = fg,
            )
        }
    }
}

// CSS color-mix helper.
private fun Color.blendOverSurface(base: Color): Color = Color(
    red = red * alpha + base.red * (1 - alpha),
    green = green * alpha + base.green * (1 - alpha),
    blue = blue * alpha + base.blue * (1 - alpha),
    alpha = 1f,
)
