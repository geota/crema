package coffee.crema.ui.screens

import coffee.crema.core.ShotStep
import coffee.crema.ui.brewDose
import coffee.crema.ui.coffeeButton
import coffee.crema.core.CoffeeButton
import coffee.crema.ui.components.textColor
import coffee.crema.ui.steamRun
import coffee.crema.ui.brewlog.StopContainer
import coffee.crema.ui.brewlog.StopContent
import coffee.crema.ui.onRecipeShot
import coffee.crema.ui.recipeShotProfile
import coffee.crema.ui.weightChipInput
import coffee.crema.ui.doseStepperLine
import coffee.crema.ui.grinderApplyNote

import coffee.crema.ui.grinderRailDot
import coffee.crema.ui.probeButtonLine
import coffee.crema.ui.probeRailDot
import coffee.crema.ui.components.scaleUp
import coffee.crema.ui.components.recordPressShown
import coffee.crema.ui.components.rememberPressShown
import coffee.crema.ui.components.SteamProbeLine
import coffee.crema.ui.components.steamProbeControls
import coffee.crema.ui.LiveReadouts
import coffee.crema.ui.LiveTelemetry
import coffee.crema.ui.weightReadout
import coffee.crema.ui.effectivePreinf
import coffee.crema.ui.fromCup
import coffee.crema.ui.WaterPourText
import coffee.crema.ui.brewlog.BIG_BUTTON
import coffee.crema.ui.brewlog.PressGuard
import coffee.crema.ui.brewlog.gramsText
import coffee.crema.ui.brewlog.Shows
import coffee.crema.ui.brewlog.pressOf
import coffee.crema.ui.brewlog.OnPage
import coffee.crema.ui.brewlog.quickControlsShown
import coffee.crema.ui.brewlog.watchPresses
import coffee.crema.ui.effectiveBrew
import coffee.crema.ui.waterRunning
import coffee.crema.ui.quickSavePlan

import coffee.crema.ui.UNKNOWN_VALUE
import coffee.crema.ui.awaitingHubValues
import coffee.crema.ui.gate
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.activeBag
import coffee.crema.ui.activeGrinder
import coffee.crema.ui.brewGrindView
import coffee.crema.ui.followSuggestion
import coffee.crema.ui.grindHeaderText
import coffee.crema.ui.liveGrinders
import coffee.crema.ui.unsavedGrindExplanation
import coffee.crema.ui.wakeLabel
import coffee.crema.beans.savedGrind
import coffee.crema.ui.fmt
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.beans.beanDaysOffRoast
import coffee.crema.beans.isFrozen
import coffee.crema.ui.activeProfile
import coffee.crema.ui.convertPressure
import coffee.crema.ui.Measurement
import coffee.crema.ui.convertTemp
import coffee.crema.ui.convertVolume
import coffee.crema.ui.convertWeight
import coffee.crema.ui.formatTankLevel
import coffee.crema.ui.formatRatio
import coffee.crema.ui.stopIcon
import coffee.crema.ui.stopText
import coffee.crema.ui.formatTemp
import coffee.crema.ui.formatTempCompact
import coffee.crema.ui.formatWeight
import coffee.crema.ui.freshnessColor
import coffee.crema.ui.modeLabel
import coffee.crema.ui.modeRunningSub
import coffee.crema.ui.modeTargetSeconds
import coffee.crema.ui.hotWaterCardTarget
import coffee.crema.ui.hotWaterDose
import coffee.crema.ui.hotWaterRestingAmount
import coffee.crema.ui.rememberModeTargets
import coffee.crema.beans.roastBand
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.Bean
import coffee.crema.core.ExitMetric
import coffee.crema.core.MachineState
import coffee.crema.core.ScaleRole
import coffee.crema.core.VesselReadout
import coffee.crema.core.ModeTargets
import coffee.crema.core.StopReason
import coffee.crema.core.TimeToReadyView
import coffee.crema.core.TtrCopy
import coffee.crema.core.TtrStatus
import coffee.crema.ui.TTR_CARD_TAG
import coffee.crema.ui.TtrBar
import coffee.crema.ui.heating
import coffee.crema.ui.rememberTtrTick
import coffee.crema.ui.timeToReadyAtWallMs
import coffee.crema.ui.timeToReadyCopy
import coffee.crema.ui.ttrSpoken
import coffee.crema.ui.ttrWarmed
import coffee.crema.ui.ttrTemps
import coffee.crema.core.Roaster
import coffee.crema.profiles.CremaProfile
import coffee.crema.profiles.rankProfilesForPicker
import coffee.crema.beans.rankBeansForPicker
import coffee.crema.beans.searchBeans
import coffee.crema.beans.stripBeans
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import coffee.crema.core.steamAtTemperature
import coffee.crema.core.groupAtTemperature
import coffee.crema.core.machineNotReady
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.brewPickLock
import coffee.crema.ui.hubLinkDown
import coffee.crema.ui.hubRunShown
import coffee.crema.ui.cupShot
import coffee.crema.ui.openShot
import coffee.crema.ui.brewlog.Covered
import coffee.crema.ui.hubShotSteps
import coffee.crema.ui.pickerDocRecipes
import coffee.crema.ui.pickerHub
import coffee.crema.ui.estimateLabel
import coffee.crema.ui.headerLine
import coffee.crema.ui.selectedRecipe
import coffee.crema.ui.withDose
import coffee.crema.ui.runnerRecipe
import coffee.crema.ui.selectedDocRecipe
import androidx.compose.ui.platform.testTag
import coffee.crema.ui.StopTargetsView
import coffee.crema.ui.yieldTargetOn
import coffee.crema.ui.components.CremaAnchoredPopup
import coffee.crema.ui.components.CremaCard
import coffee.crema.ui.components.BrewStatus
import coffee.crema.ui.components.BrewStatusCard
import coffee.crema.ui.components.DialInCard
import coffee.crema.ui.components.MessageAnchorSlot
import coffee.crema.ui.components.brewStatusOf
import coffee.crema.ui.components.messageAnchor
import coffee.crema.ui.components.EmptyBagBanner
import coffee.crema.ui.components.VesselChip
import coffee.crema.ui.components.VesselLine
import coffee.crema.ui.components.VesselSheet
import coffee.crema.ui.components.VesselSheets
import coffee.crema.ui.tileVessel
import coffee.crema.ui.components.rememberVesselSheet
import coffee.crema.ui.picksVessels
import coffee.crema.ui.rememberVessel
import coffee.crema.ui.restingWeightG
import coffee.crema.ui.components.CremaFreshnessChip
import coffee.crema.ui.components.CremaHeaderBlock
import coffee.crema.ui.components.HeaderBlockLine
import coffee.crema.ui.components.HeaderLineStyle
import coffee.crema.ui.components.CremaNavigationRail
import coffee.crema.ui.components.CremaSearchPill
import coffee.crema.ui.components.CremaValueUnit
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.RoasterMarkAvatar
import coffee.crema.ui.components.SteamRestingCard
import coffee.crema.ui.components.SteamRunCard
import coffee.crema.ui.components.hasSteamRestingCard
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.components.CremaIconButton
import coffee.crema.ui.components.CremaIconTone
import coffee.crema.ui.cupSteam
import coffee.crema.ui.steamTimeShownS
import kotlin.math.max
import kotlin.math.roundToInt

/*
 * Brew — the hero dashboard (M1, read-only telemetry + machine control foot).
 *
 * A faithful port of the tablet design (prototype/tablet/brew-screen.jsx + the
 * web BrewDashboard): rail | column { header twin-block, body grid[248dp | 1fr],
 * foot(split) }. Every value reads from the live `MainUiState` the core decodes;
 * the four channel cards, timer, ratio, phase, and limits are driven by real
 * telemetry, and the foot's Coffee / Stop / mode chips drive machine control.
 *
 * M1 scope (what is deliberately NOT here yet):
 *  • The live chart is a static placeholder (M2 — pairs with per-frame phase fill).
 *  • Coffee does a DIRECT espresso request, not the gated profile-upload start
 *    sequence (lazy sync → await ProfileUploadCompleted → pre-shot flush → 500ms
 *    guard). That sequence is M2; for now Coffee brews whatever profile the DE1
 *    already has loaded, and the header selection is display-only.
 *  • The bean block is an honest empty state — the bean library is M3.
 *  • Quick Controls opens nothing yet (the bottom sheet is M2).
 */
@Composable
fun BrewScreen(
    vm: MainViewModel,
    onNav: (String) -> Unit,
    onConnect: (String) -> Unit,
    /** Opens Settings on a section. */
    onSettings: (String) -> Unit = { onNav("settings") },
) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val flowCalUi by vm.flowCal.ui.collectAsStateWithLifecycle()
    val connected = ui.bleState == De1BleManager.State.READY
    val scaleConnected = ui.scaleState == ScaleBleManager.State.READY
    val active = ui.activeProfile()
    // This cup's chip and ready-card lines (#662), from the core.
    val cupView = remember(ui.resolvedCup, ui.brewDose(), ui.cupShot(), ui.steamMilk.view?.step, ui.recipeRun.steam, ui.brewGrindView(), ui.tempUnit, ui.weightUnit, ui.activeProfileId, ui.lastShot) { vm.cupView() }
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
    val quick = coffee.crema.ui.brewlog.rememberQuickSheet(vm, ui)
    vm.pressGuard.OnPage()
    // Brew's mode follows the selection (brew-modes §2): a recipe is Manual.
    val manualRecipe = ui.selectedRecipe()
    // The runner brews any recipe, one with no hand-brew form too (#1066).
    val runnerRecipe = ui.runnerRecipe()
    // Its shot shows on the espresso page (#856, X56), with the step's own targets.
    val shotSteps = coffee.crema.ui.brewlog.rememberRecipeShot(vm, ui, runnerRecipe)
    val recipeShot = shotSteps != null
    // Before Start, a recipe with a shot has this page too, with its own profile and cup.
    val readyShot = coffee.crema.ui.brewlog.recipeReadyOnBrew(vm, ui, runnerRecipe).takeIf { !recipeShot }
    val shotUi = if (recipeShot) ui.onRecipeShot() else if (readyShot != null) ui.copy(resolvedCup = readyShot.cup) else ui
    val shotProfile = if (recipeShot) ui.recipeShotProfile() else readyShot?.profile ?: active
    // What shows only at rest goes as a recipe's shot starts.
    val shotPage = running || recipeShot
    val docPick = ui.selectedDocRecipe()
    // On a remote, the hub's run (#859). Its shot keeps the espresso page.
    val hubRun = ui.hubRunShown()
    val hubPage = hubRun?.takeIf { manualRecipe == null && runnerRecipe == null && !running }
    val pickLock = ui.brewPickLock()
    val pickRecipes = remember(ui.brewRecipes, ui.builtinRecipes, ui.hiddenBuiltinRecipes, ui.brewLibrary.libraryOrder) {
        coffee.crema.ui.brewlog.visibleBrewRecipes(ui.brewRecipes, "", ui.builtinRecipes, ui.hiddenBuiltinRecipes, order = ui.brewLibrary.libraryOrder)
    }
    var newRecipe by rememberSaveable { mutableStateOf(false) }
    // Manual's "Duplicate to edit" (a built-in) or "Edit recipe" (the user's
    // own), here and in the picker's foot: the editor opens over Brew and
    // Save comes back with the saved recipe selected.
    val editRecipe: (coffee.crema.core.BrewRecipe) -> Unit = { r ->
        vm.editRecipeDoc(coffee.crema.ui.recipes.RecipeDocOwner.BREW, r.id)
    }

    androidx.compose.runtime.CompositionLocalProvider(coffee.crema.ui.brewlog.LocalOpenQuick provides quick::open) {
    Row(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
        CremaNavigationRail(
            active = "brew",
            onNav = onNav,
            machineConnected = connected,
            scaleConnected = scaleConnected,
            onConnect = onConnect,
            devicesTab = ui.devicesTab,
            onOpenDevicesTab = vm::openDevicesTab,
            grinderDot = ui.grinderRailDot(),
            probeDot = ui.probeRailDot(),
            doseScaleConnected = ui.doseScale.link == coffee.crema.ble.ScaleBleManager.State.READY,
        )
        Column(Modifier.weight(1f).fillMaxHeight().watchPresses(vm.pressGuard)) {
            val chipShown = coffee.crema.ui.brewlog.cupChipShown(vm, ui, cupView, manualRecipe != null || runnerRecipe != null, runnerRecipe, hubPage)
            // A recipe's is in the header, where it moves nothing.
            val chipInHeader = manualRecipe != null || docPick != null || hubRun != null
            BrewHeader(
                active = active,
                chip = if (chipShown && chipInHeader && cupView?.chip != null) { { coffee.crema.ui.components.CupChip(cupView, ui, vm, slim = true) } } else null,
                run = ui.effectiveBrew(),
                preinfS = ui.effectivePreinf(),
                profiles = ui.profiles,
                // Brew's picker: the one place a profile pick leaves Manual (§2).
                onSelectProfile = vm::pickProfile,
                recipe = manualRecipe,
                // A remote picks the hub's recipes, never its own (O1).
                recipes = if (ui.pickerHub() != null) emptyList() else pickRecipes,
                docRecipe = docPick,
                brewDose = ui.brewDose()?.takeIf { it.recipeId == (docPick?.id ?: manualRecipe?.id) }?.view,
                docRecipes = ui.pickerDocRecipes(),
                recipesInOrder = { rows -> ui.brewLibrary.inLibraryOrder(rows) { (it as? coffee.crema.ui.DocRecipe)?.id ?: (it as coffee.crema.core.BrewRecipe).id } },
                hub = ui.pickerHub(),
                hubRun = hubRun,
                remoteCaption = { coffee.crema.ui.components.RemotePickerCaption(ui, Modifier.padding(start = 10.dp, top = 8.dp)) },
                onPickRecipe = { vm.pickRecipe(it) },
                pickLock = pickLock,
                onOpenRecipes = { onNav(coffee.crema.ui.NavRestore.PROFILES_RECIPES) },
                recipeNotice = {
                    coffee.crema.ui.brewlog.RecipeMigrationNotice(
                        ui.recipeMigrationNotice,
                        onDismiss = vm::dismissRecipeMigrationNotice,
                        modifier = Modifier.padding(bottom = 6.dp),
                    )
                },
                onNewRecipe = { newRecipe = true },
                onEditRecipe = {
                    manualRecipe?.let(editRecipe) ?: docPick?.let { vm.editRecipeDoc(coffee.crema.ui.recipes.RecipeDocOwner.BREW, it.id) }
                },
                recipeEditIsCopy = (manualRecipe?.id ?: docPick?.id)?.let(vm::isBuiltinRecipe) ?: false,
                uploading = ui.profileUploading,
                uploadProgress = ui.profileUploadProgress,
                weightUnit = ui.weightUnit,
                tempUnit = ui.tempUnit,
                activeBean = activeBean,
                beans = ui.beans,
                roasters = ui.roasters,
                onSelectBean = vm::setActiveBean,
                onOpenQuick = quick::open,
                recipeQuick = ui.quickControlsShown(),
                // Footer/empty-state routes — mirror ProfilesScreen/BeansScreen wiring
                // (start a fresh editor in the VM, then route to its screen).
                onOpenProfiles = { onNav(coffee.crema.ui.NavRestore.PROFILES_ONLY) },
                onNewProfile = { vm.startNewProfile(coffee.crema.core.SaveOrigin.Brew); onNav("profile-edit") },
                // Edit the active profile — custom edits in place, built-in edits a
                // copy (ProfilesScreen parity); no active profile → start a new one.
                onEditProfile = {
                    when {
                        active == null -> vm.startNewProfile(coffee.crema.core.SaveOrigin.Brew)
                        active.source == "custom" -> vm.startEditProfile(active.id, coffee.crema.core.SaveOrigin.Brew)
                        else -> vm.duplicateProfile(active.id, coffee.crema.core.SaveOrigin.Brew)
                    }
                    onNav("profile-edit")
                },
                onOpenBeans = { onNav("beans") },
                onNewBean = { onNav("beans") },
                // Edit the active bag in the full bean editor (BeansScreen parity);
                // no active bean → route to Beans to add one.
                onEditBean = {
                    if (activeBean != null) { vm.startEditBean(activeBean.id); onNav("bean-edit") }
                    else onNav("beans")
                },
                grinderBlock = { GrinderBlock(vm, ui, onNav) },
            )
            if (chipShown && !chipInHeader) coffee.crema.ui.components.CupChip(cupView, ui, vm, Modifier.padding(start = 20.dp, top = 2.dp, bottom = 2.dp))
            EmptyBagBanner(ui, onSelectBag = vm::setActiveBean, Modifier.padding(start = 20.dp, end = 20.dp, top = 2.dp, bottom = 4.dp))
            // The espresso page has no banner of its own for a lost hub.
            if (hubRun != null && hubPage == null && ui.hubLinkDown()) Box(Modifier.padding(horizontal = 20.dp, vertical = 4.dp)) { coffee.crema.ui.brewlog.HubRunBanner(ui) }
            if (hubPage != null) coffee.crema.ui.brewlog.HubRunBody(
                vm, ui, hubPage, wide = true, modifier = Modifier.weight(1f).fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp),
            ) else if (runnerRecipe != null && !recipeShot && readyShot == null) coffee.crema.ui.brewlog.RecipeRunnerBody(
                vm = vm,
                ui = ui,
                recipe = runnerRecipe,
                wide = true,
                modifier = Modifier.weight(1f).fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp),
                onNav = onNav,
                onSettings = onSettings,
                channels = { LiveReadouts(vm.live) { live -> ChannelsRow(ui = ui, live = live, active = null, readOnly = true, fourFrom = 900.dp) } },
            ) else Row(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .padding(horizontal = 20.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                // Left column (248dp). Fixed cards top + bottom; the Phase card takes
                // the flexible middle and scrolls its phase list internally, so adding
                // the Last-shot card never pushes anything off-screen.
                Column(
                    modifier = Modifier
                        .width(248.dp)
                        .fillMaxHeight(),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    // The timer also runs during a service mode (steam / hot
                    // water / flush), fed by the VM's mode clock — the steaming
                    // countdown the web head pill shows (issue: steam timer).
                    val mode = modeLabel(ui.machineStateName)
                    val doseOpen = if (readyShot != null && ui.machineStateName != MachineState.HotWaterRinse) ui.openShot(runnerRecipe?.id) else null
                    // The status card (machine error → can't start → maintenance
                    // due) takes the Last shot / Dial-in slot, at rest only: a
                    // shot or a mode needs the column's height.
                    val status = if (shotPage || mode != null) null else brewStatusOf(
                        ui.machineError, ui.shotStartError, ui.maintenanceReadout, ui.maintenanceDismissed,
                        flowCalibration = coffee.crema.ui.components.flowCalStatusDetail(flowCalUi.view),
                        shotStartConnect = ui.shotStartConnect,
                    )
                    LiveReadouts(vm.live) { live ->
                        TimerCard(
                            running = running || mode != null,
                            elapsedMs = if (running) live.shotElapsedMs else live.modeElapsedMs,
                            phase = ui.shotPhase,
                            modeLabel = if (running) null else mode,
                            substate = ui.machineSubstate,
                            stateKnown = !connected || ui.machineStateName != null,
                            // #671: while the DE1 heats after a wake, when it will be ready.
                            ttr = ui.timeToReady,
                            ttrFromWallMs = ui.timeToReadyFromWallMs,
                            tempUnit = ui.tempUnit,
                        )
                        // A recipe's ready page plans a drink: what rests on the scale is no part of it.
                        val planned = readyShot?.cup
                        // The shot's line has the ratio, over the steps (X91).
                        if (doseOpen != null) Unit
                        else if (planned != null) RatioCard(formatRatio(planned.dose.value, planned.yieldG.value), "${gramsText(planned.dose.value, ui.weightUnit)} → ${gramsText(planned.yieldG.value, ui.weightUnit)}")
                        else RatioCard(
                            // Web BrewDashboard: `1:{shotWeight == null ? '—' : …}` — em-dash, never a fake 0.
                            formatRatio(shotProfile?.dose ?: 18f, ratioWeight(ui.lastShot?.yieldG, ui.restingWeightG(rememberVessel(ui, live, ScaleRole.Cup), live), running)),
                            shotProfile?.takeIf { it.ratio > 0f }?.let { "· target ${formatRatio(it.dose, it.yieldOut)}" },
                        )
                    }
                    // Steam / hot water / flush run no profile, so the phase
                    // list has nothing to say — this slot otherwise sits on
                    // "Idle" above a static segment track for the whole mode.
                    // Handing it to the mode costs no vertical space, which is
                    // the whole point: a header banner would have taken ~55dp
                    // off the chart, and a 7" tablet in landscape is 600dp tall
                    // and has none to give (geota/crema#57).
                    // Idle with a bag that has history and no session Last-shot
                    // card → the dial-in card (below Limits) is the "what's
                    // next" surface, and the static phase preview yields its
                    // slot: on a 600dp-tall column the preview was an empty
                    // sliver anyway, and the freed height is what lets the
                    // card show its "next time" plan.
                    val dialInShot = if (!shotPage && readyShot == null && ui.lastShot == null) {
                        ui.activeBeanId?.let { bid ->
                            // Machine shots only (issue #10): a logged pourover
                            // on the same bag must not seed the DE1 dial-in
                            // card — its grind belongs to another instrument.
                            remember(ui.history.version, bid) { vm.lastMachineShotOf(bid) }
                        }
                    } else null
                    val steamRun = ui.steamRun()
                    val hubSteps = if (running) ui.hubShotSteps() else null
                    if (shotSteps != null || hubSteps != null) {
                        // As tall as its steps; Stop conditions stay at the column's foot.
                        Box(Modifier.weight(1f)) { coffee.crema.ui.brewlog.RecipeShotSteps(vm, ui, shotSteps ?: hubSteps!!, phone = false) }
                    } else if (readyShot != null && runnerRecipe != null && ui.machineStateName != MachineState.HotWaterRinse) {
                        // The recipe's steps have the Phase card's place, under
                        // water or steam that runs without it. The foot has its Stop.
                        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            coffee.crema.ui.brewlog.RunningFlowCard(vm, ui)
                            coffee.crema.ui.brewlog.RecipeReadySteps(vm, ui, runnerRecipe, shot = doseOpen, onSettings = onSettings)
                            coffee.crema.ui.brewlog.RecipeStatusLines(ui)
                        }
                    } else if (mode != null && steamRun != null) {
                        // Steam from milk weight (#848): when it stops, −5 s and Stop.
                        LiveReadouts(vm.live) { live ->
                            SteamRunCard(ui, steamRun, live.modeElapsedMs, wide = true, onStopSooner = vm.steamMilk::stopSooner, onStop = vm::stopShot)
                        }
                        Spacer(Modifier.weight(1f))
                    } else if (mode != null) {
                        val t = rememberModeTargets(ui)
                        LiveReadouts(vm.live) { live ->
                            ModeCard(
                                label = when (ui.machineStateName) {
                                    MachineState.Steam -> "Steam"
                                    MachineState.HotWater -> "Hot water"
                                    else -> "Flush"
                                },
                                icon = when (ui.machineStateName) {
                                    MachineState.Steam -> "cloud"
                                    MachineState.HotWater -> "drop"
                                    else -> "sparkle"
                                },
                                elapsedMs = live.modeElapsedMs,
                                targetS = modeTargetSeconds(ui.machineStateName, t, ui.hotWaterTarget) ?: 0f,
                                // A remote before the hub's first snapshot doesn't know the targets.
                                target = if (ui.awaitingHubValues) Measurement(UNKNOWN_VALUE, "") else when (ui.machineStateName) {
                                    MachineState.Steam -> convertTemp(t.steamTempC, ui.tempUnit)
                                    MachineState.HotWater -> hotWaterCardTarget(ui.hotWaterTarget, ui.volumeUnit)
                                    else -> convertTemp(t.flushTempC, ui.tempUnit)
                                },
                                color = when (ui.machineStateName) {
                                    MachineState.Steam -> CremaTheme.telemetry.modeSteam
                                    MachineState.HotWater -> CremaTheme.telemetry.modeWater
                                    else -> CremaTheme.telemetry.modeFlush
                                },
                                water = ui.waterRunning(live),
                            )
                        }
                        // The card wraps its content instead of inheriting the
                        // Phase card's weight: a mode has three short lines, and
                        // stretched over the leftover height of a 10" column it
                        // read as a mostly-empty box. The slack goes here, so
                        // Last shot stays anchored to the column's bottom edge
                        // exactly where Phase leaves it.
                        Spacer(Modifier.weight(1f))
                    } else if (!running && ui.hasSteamRestingCard()) {
                        // The phase preview yields its slot to the steam card.
                        SteamRestingCard(ui, wide = true, onTopUp = vm.steamMilk::topUp, onCalibrate = vm.steamMilk::openCalibration)
                        Spacer(Modifier.weight(1f))
                    } else if (dialInShot != null && status == null) {
                        // Same wrap-plus-spacer treatment while the dial-in card
                        // owns the bottom slot — Limits + card stay anchored.
                        Spacer(Modifier.weight(1f))
                    } else {
                        PhaseCard(
                            active = active,
                            running = running,
                            frame = ui.shotFrame,
                            steps = ui.shotSteps,
                            phase = ui.shotPhase,
                            modifier = Modifier.weight(1f),
                        )
                    }
                    // These end a shot, never a steam, hot water or flush, whose water
                    // would count toward the shot's volume here.
                    // Before a recipe's Start they would be the picked profile's.
                    if (mode == null && readyShot == null) LiveReadouts(vm.live) { live ->
                        LimitsCard(
                            // The core's projection is the ONLY stop-condition
                            // source now — no scalePresent / volumeStopWithScale /
                            // active-yield re-derivation (geota/crema#56).
                            stopTargets = ui.stopTargets,
                            targetsKnown = !ui.awaitingHubValues,
                            scaleWeightG = ui.restingWeightG(rememberVessel(ui, live, ScaleRole.Cup), live),
                            shotVolume = live.shotVolume,
                            shotElapsedMs = live.shotElapsedMs,
                            weightUnit = ui.weightUnit,
                            volumeUnit = ui.volumeUnit,
                        )
                    }
                    if (!shotPage && readyShot == null) coffee.crema.ui.components.CupLines(cupView, ui, vm)
                    if (status != null) {
                        // Dismissing it brings Last shot / Dial-in back.
                        BrewStatusCard(
                            status = status,
                            onOpenMaintenance = { onNav("settings") },
                            onDismiss = {
                                when (status) {
                                    is BrewStatus.StartBlocked -> vm.dismissShotStartError()
                                    is BrewStatus.MaintenanceDue -> vm.dismissMaintenance()
                                    is BrewStatus.MachineError, is BrewStatus.FlowCalibration -> Unit
                                }
                            },
                            onOpenFlowCalibration = { flowCalUi.view?.activeProfileId?.let(vm.flowCal::open) },
                            onConnectScale = { vm.dismissShotStartError(); onConnect("scale") },
                        )
                    } else if (!shotPage && ui.lastShot != null) {
                        LastShotCard(
                            last = ui.lastShot!!,
                            dose = active?.dose ?: 18f,
                            weightUnit = ui.weightUnit,
                            tempUnit = ui.tempUnit,
                            pressureUnit = ui.pressureUnit,
                            stopReason = ui.lastStopReason,
                            onClick = { vm.openShotInHistory(ui.lastShot!!.id); onNav("history") },
                        )
                    } else if (dialInShot != null) {
                        // Dial-in card — the active bag's last STORED shot + its
                        // "next time" plan (bean-workflow-unify §A2). Only when
                        // no session Last-shot card is up, so the same shot is
                        // never described twice. This is the column's FIXED
                        // bottom slot, so grant the plan only the lines that
                        // measurably fit — on a 600dp-tall window an unbounded
                        // card used to clip its own button.
                        BoxWithConstraints {
                            val planLines =
                                if (constraints.hasBoundedHeight)
                                    ((maxHeight - 112.dp) / 16.dp).toInt().coerceIn(0, 3)
                                else 3
                            DialInCard(
                                shot = dialInShot,
                                weightUnit = ui.weightUnit,
                                onStart = { vm.startFromShot(dialInShot.id) },
                                onOpen = { vm.openShotInHistory(dialInShot.id); onNav("history") },
                                planMaxLines = planLines,
                            )
                        }
                    }
                }
                // Right column (fills remainder).
                Column(
                    modifier = Modifier.weight(1f).fillMaxHeight(),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    // Tap-to-tare (issue #37): the weight card doubles as a tare
                    // button while a scale is connected. During a shot nothing is
                    // sent (it would corrupt stop-at-weight) and the tap says why.
                    val recipePage = recipeShot || readyShot != null
                    LiveReadouts(vm.live) { live ->
                        ChannelsRow(
                            ui = shotUi,
                            live = live,
                            active = shotProfile,
                            // A recipe's weight tile only shows, as on its step page.
                            readOnly = recipePage,
                            onTareScale = if (scaleConnected && !recipePage) vm::tapToTare else null,
                            onTareDose = if (recipePage) null else vm::tareDoseScale,
                            onChip = if (recipePage) null else { role, vessel -> coffee.crema.ui.components.onVesselChip(vm, ui, role, vessel) { vesselSheet.open(VesselSheet.Kind.PICKER, role) } },
                            onHold = if (!ui.picksVessels || recipePage) null else { role -> vesselSheet.open(VesselSheet.Kind.PICKER, role) },
                            onLedger = if (espressoActive || recipePage) null else { role -> vesselSheet.open(VesselSheet.Kind.LEDGER, role) },
                            flowChip = { coffee.crema.ui.components.FlowCalChip(flowCalUi.view, compact = false, onOpen = vm.flowCal::open) },
                        )
                    }
                    // The live chart fills the remainder. Hosted in a Surface
                    // (not CremaCard) so the Canvas chart can fillMaxSize.
                    Surface(
                        modifier = Modifier.weight(1f).fillMaxWidth(),
                        shape = MaterialTheme.shapes.medium,
                        color = MaterialTheme.colorScheme.surfaceContainer,
                    ) {
                        // #671: at rest while the DE1 heats after a wake, the
                        // warm-up (head temperature, projection, target).
                        val warmup = ui.timeToReady?.takeIf {
                            it.heating && !shotPage && modeLabel(ui.machineStateName) == null
                        }
                        if (warmup != null) {
                            LiveReadouts(vm.live) { live ->
                                coffee.crema.ui.WarmupChart(
                                    headC = live.headTemp,
                                    view = warmup,
                                    readyAtWallMs = ui.timeToReadyAtWallMs,
                                    tempUnit = ui.tempUnit,
                                    modifier = Modifier.fillMaxSize().padding(start = 8.dp, end = 8.dp, top = 12.dp, bottom = 8.dp),
                                )
                            }
                        } else if (readyShot != null && modeLabel(ui.machineStateName) == null) {
                            // The recipe's planned curve, until its shot starts.
                            CanvasProfilePreview(readyShot.profile.segments, Modifier.fillMaxSize().padding(8.dp).alpha(0.75f).testTag("recipe-plan"))
                        } else ShotCurve(vm, ui)
                    }
                }
            }
            LiveReadouts(vm.live) { live ->
                BrewFoot(
                    // #671: "Heating · ~3 min" while the DE1 heats after a wake.
                    machineState = ui.timeToReady?.takeIf { it.heating }
                        ?.let { timeToReadyCopy(it)?.foot?.ifEmpty { null } }
                        ?: ui.machineState,
                    machineStateName = ui.machineStateName,
                    machineSubstate = ui.machineSubstate,
                    scaleName = ui.scaleName,
                    steamTemp = live.steamTemp,
                    steamProbeSub = ui.probeButtonLine(phone = false),
                    waterLevelMm = live.waterLevelMm,
                    modeElapsedMs = live.modeElapsedMs,
                    profileUploading = ui.profileUploading,
                    targets = rememberModeTargets(ui),
                    hotWaterTarget = ui.hotWaterTarget,
                    targetsKnown = !ui.awaitingHubValues,
                    tempUnit = ui.tempUnit,
                    volumeUnit = ui.volumeUnit,
                    waterLevelUnit = ui.waterLevelUnit,
                    connected = connected,
                    scaleConnected = scaleConnected,
                    coffeeShows = ui.coffeeButton(),
                    wakeLabel = ui.wakeLabel(),
                    onPower = { if (ui.machineStateName == MachineState.Sleep) vm.wake() else vm.sleep() },
                    // X60: each acts on what it showed when touched (Stop or its start).
                    onSteam = { stop -> vm.modeTap(MachineState.Steam, stop) },
                    onHotWater = { stop -> vm.modeTap(MachineState.HotWater, stop) },
                    onFlush = { stop -> vm.modeTap(MachineState.HotWaterRinse, stop) },
                    // Gated start: upload the active profile, await completion, guard,
                    // then Espresso (vm.startShot). Stop is a direct Idle request,
                    // and also cancels a start still pending (05 F2).
                    onCoffee = vm::coffeeTap,
                    pressGuard = vm.pressGuard,
                    water = ui.waterRunning(live),
                    // Manual (§3): Steam and Flush go, Hot water stays, and
                    // Coffee becomes Start brew (the session's controls while it runs).
                    manualControls = runnerRecipe?.let { r -> { coffee.crema.ui.brewlog.RecipeRunnerControls(vm, ui, r) } },
                    coffeePlace = hubPage?.takeIf { !espressoActive && !ui.shotStarting }?.let { run -> { coffee.crema.ui.brewlog.HubRunFoot(vm, ui, run) } },
                    // A temporary message's strip sits on top of this bar.
                    modifier = Modifier.messageAnchor(MessageAnchorSlot.Controls),
                )
            }
            if (quick.shows(ui)) {
                vm.pressGuard.Covered()
                // A recipe's own shot, in place of the profile's values (X91).
                val shot = coffee.crema.ui.brewlog.rememberQuickShot(vm, ui)
                // The core's dial for the profile on screen (range, anchor,
                // pre-infusion seed): recomputed when the profile changes.
                val brewDial = remember(ui.activeProfileId, ui.profiles, ui.mirroredProfileJson) { vm.brewDial() }
                val cupSteam = ui.cupSteam()
                androidx.compose.runtime.CompositionLocalProvider(coffee.crema.ui.components.LocalSheetDrafts provides quick.drafts) {
                QuickControlsSheet(
                    shot = shot,
                    brewDial = if (shot != null) shot.dial else brewDial,
                    active = active,
                    cup = ui.resolvedCup,
                    fromCup = { ui.fromCup(it) },
                    // Another profile isn't this recipe's, and picking one would only change what comes after it.
                    pinnedProfiles = if (shot != null) emptyList() else ui.profiles.filter { it.pinned },
                    favBeans = stripBeans(ui.beans),
                    activeProfileId = ui.activeProfileId,
                    activeBeanId = ui.activeBeanId,
                    autoTare = ui.autoTare,
                    stopOnWeight = ui.stopOnWeight,
                    // Not for a recipe's shot: Start loads its profile, which turns the target on again.
                    yieldTarget = ui.yieldTargetOn().takeIf { shot == null },
                    steamEco = ui.steamEco,
                    preFlush = ui.preFlush,
                    steamPurge = ui.steamPurge,
                    channels = ui.chartChannels,
                    qcSteamTimeS = ui.steamTimeShownS().toDouble(),
                    qcSteamFlowMlS = ui.qcSteamFlowMlS.toDouble(),
                    qcSteamTempC = ui.qcSteamTempC.toDouble(),
                    qcHotWaterTempC = ui.qcHotWaterTempC.toDouble(),
                    hotWaterDose = ui.hotWaterDose(),
                    hotWaterTarget = ui.hotWaterTarget,
                    weightUnit = ui.weightUnit,
                    volumeUnit = ui.volumeUnit,
                    qcFlushTimeS = ui.qcFlushTimeS.toDouble(),
                    qcFlushTempC = ui.qcFlushTempC.toDouble(),
                    // The core's load verdict (#650): refused with the lock's
                    // note mid-shot, as Brew's picker is; the chips are off too.
                    onSelectProfile = { vm.loadProfile(it) },
                    onSelectBean = vm::setActiveBean,
                    profileLock = pickLock?.note,
                    onSetCup = if (shot != null) shot::set else vm::setCupValue,
                    onResetCup = vm::resetQuickControls,
                    onYieldMode = if (shot != null) shot::mode else vm::setCupYieldMode,
                    quickSave = ui.quickSavePlan(),
                    onQuickSave = { name, asked -> vm.quickSave(name, asked) },
                    onSaveToProfile = { vm.quickSave(toProfile = true) },
                    onAutoTare = vm::setAutoTare,
                    onStopOnWeight = vm::setStopOnWeight,
                    onYieldTarget = vm::setYieldTarget,
                    onSteamEco = vm::setSteamEco,
                    onPreFlush = vm::setPreFlush,
                    onSteamPurge = vm::setSteamPurge,
                    probe = ui.steamProbeControls(vm),
                    steamLine = { time, changing, onChange ->
                        SteamProbeLine(ui, what = time, changing = changing, onChange = onChange)
                        coffee.crema.ui.components.SteamCardLine(ui, time, onCalibrate = { quick.close(); vm.steamMilk.openCalibration() })
                    },
                    cupSteam = cupSteam,
                    onCupSteam = { set -> cupSteam?.let { vm.setSteamStep(it, set) } },
                    onSteamTime = { vm.setQcSteamTime(it.toFloat()) },
                    onSteamFlow = { vm.setQcSteamFlow(it.toFloat()) },
                    onSteamTemp = { vm.setQcSteamTemp(it.toFloat()) },
                    onHotWaterTemp = { vm.setQcHotWaterTemp(it.toFloat()) },
                    onHotWaterDose = vm::setHotWaterDose,
                    onFlushTime = { vm.setQcFlushTime(it.toFloat()) },
                    onFlushTemp = { vm.setQcFlushTemp(it.toFloat()) },
                    // Brew's grind from the core (#488 round 2): the header reads the same view.
                    grindView = ui.brewGrindView(),
                    unsavedGrindExplanation = ui.unsavedGrindExplanation(),
                    onGrind = { vm.setQcGrind(it.toFloat()) },
                    onGrindText = vm::setQcGrindText,
                    doseLine = ui.doseStepperLine(coffee.crema.ui.rememberDoseVesselLine(ui, vm.live)),
                    onDoseAction = vm::onDoseStepperAction,
                    grinderApplyNote = ui.grinderApplyNote(),
                    onUndoGrinderApply = vm::undoGrinderApply,
                    onToggleChannel = vm::toggleChartChannel,
                    onDismiss = quick::close,
                    gate = ui::gate,
                )
                }
            }
        }
    }
    }
    // The recipe editor on this tab: Duplicate to edit, + New recipe.
    coffee.crema.ui.recipes.RecipeDocEditorSheet(vm, owner = coffee.crema.ui.recipes.RecipeDocOwner.BREW)
    if (newRecipe) coffee.crema.ui.recipes.NewRecipeSheet(vm, coffee.crema.ui.recipes.RecipeDocOwner.BREW, onClose = { newRecipe = false })
}

// Which weight feeds the Ratio card: the live scale weight while running (floored
// at 0 — lifting the cup during the post-stop drip flips it crazy-negative), else
// the last shot's yield held until the next shot (web parity).
private fun ratioWeight(lastYieldG: Float?, scaleWeightG: Float?, running: Boolean): Float? =
    if (!running) (lastYieldG ?: scaleWeightG) else scaleWeightG?.coerceAtLeast(0f)

// ── Header twin-block ───────────────────────────────────────────────────────

@Composable
private fun BrewHeader(
    active: CremaProfile?,
    /** This cup's changes, in a recipe's line. */
    chip: (@Composable () -> Unit)?,
    /** The next cup's dose / yield / brew temp, and its pre-infusion (#662). */
    run: coffee.crema.ui.EffectiveBrew,
    preinfS: Double,
    profiles: List<CremaProfile>,
    onSelectProfile: (String) -> Unit,
    /** The selected recipe: Manual (brew-modes §2). Null = Espresso. */
    recipe: coffee.crema.core.BrewRecipe?,
    /** The Manual tab's rows. */
    recipes: List<coffee.crema.core.BrewRecipe>,
    /** The selected recipe when it has no hand-brew form (#1066): Manual too. */
    docRecipe: coffee.crema.ui.DocRecipe? = null,
    /** This cup's dose for the picked recipe's hand brew (#1215). */
    brewDose: coffee.crema.core.BrewDoseView? = null,
    /** The rows after [recipes]: the recipes only the runner brews. */
    docRecipes: List<coffee.crema.ui.DocRecipe> = emptyList(),
    /** Both kinds as one list, in the library's order: favorites lead (web's picker). */
    recipesInOrder: (List<Any>) -> List<Any> = { it },
    /** The hub's name on a remote (#859), whose recipes [docRecipes] then are, and its run Brew shows. */
    hub: String? = null,
    hubRun: coffee.crema.core.RecipeRunView? = null,
    /** "Remote · ‹hub›", over the picker's sections. */
    remoteCaption: @Composable () -> Unit = {},
    onPickRecipe: (String) -> Unit,
    /** The picker lock while a shot or guided brew runs (§4). */
    pickLock: coffee.crema.core.BrewPickLock?,
    onOpenRecipes: () -> Unit,
    /** The migration notice at the top of the picker's Recipes (§5.2). */
    recipeNotice: @Composable () -> Unit = {},
    onNewRecipe: () -> Unit,
    /** Duplicate (a built-in) or edit the selected recipe. */
    onEditRecipe: () -> Unit,
    /** The selected recipe is a built-in: editing makes a copy. */
    recipeEditIsCopy: Boolean,
    uploading: Boolean,
    uploadProgress: String?,
    weightUnit: String,
    tempUnit: String,
    activeBean: Bean?,
    beans: List<Bean>,
    roasters: List<Roaster>,
    onSelectBean: (String) -> Unit,
    onOpenQuick: () -> Unit,
    /** The picked recipe has a shot (X91) or a Steam step to come (#1207) that Quick Controls sets for this cup. */
    recipeQuick: Boolean = false,
    onOpenProfiles: () -> Unit,
    onNewProfile: () -> Unit,
    onEditProfile: () -> Unit,
    onOpenBeans: () -> Unit,
    onNewBean: () -> Unit,
    onEditBean: () -> Unit,
    /** The Grinder block between Profile and Bean (#488, board WideBrew2). */
    grinderBlock: @Composable () -> Unit = {},
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = 20.dp, end = 20.dp, top = 10.dp, bottom = 4.dp),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // Profile | Grinder | Bean, evenly spaced, today's divider between each.
        Box(Modifier.weight(1f)) { ProfileBlock(
            active = active,
            chip = chip,
            run = run,
            preinfS = preinfS,
            profiles = profiles,
            onSelect = onSelectProfile,
            recipe = recipe,
            recipes = recipes,
            docRecipe = docRecipe,
            brewDose = brewDose,
            docRecipes = docRecipes,
            recipesInOrder = recipesInOrder,
            hub = hub,
            hubRun = hubRun,
            remoteCaption = remoteCaption,
            onPickRecipe = onPickRecipe,
            pickLock = pickLock,
            onOpenRecipes = onOpenRecipes,
            recipeNotice = recipeNotice,
            onNewRecipe = onNewRecipe,
            onEditRecipe = onEditRecipe,
            uploading = uploading,
            uploadProgress = uploadProgress,
            weightUnit = weightUnit,
            tempUnit = tempUnit,
            onOpenLibrary = onOpenProfiles,
            onNew = onNewProfile,
            onEdit = onEditProfile,
        ) }
        Box(Modifier.width(1.dp).height(44.dp).background(MaterialTheme.colorScheme.outlineVariant))
        Box(Modifier.weight(1f)) { grinderBlock() }
        Box(Modifier.width(1.dp).height(44.dp).background(MaterialTheme.colorScheme.outlineVariant))
        BeanBlock(
            activeBean = activeBean,
            beans = beans,
            roasters = roasters,
            onSelect = onSelectBean,
            onOpenLibrary = onOpenBeans,
            onNew = onNewBean,
            onEdit = onEditBean,
        )
        if ((recipe != null || docRecipe != null) && recipeQuick) {
            CremaIconButton(icon = "sliders-horizontal", onClick = onOpenQuick, tone = CremaIconTone.Tonal, contentDescription = "Quick Controls")
        }
        if (recipe != null || docRecipe != null) {
            // The recipe's editor has Quick Controls' place (§3).
            RecipeEditPill(
                label = if (recipeEditIsCopy) "Duplicate to edit" else "Edit recipe",
                icon = if (recipeEditIsCopy) "copy" else "pencil-simple",
                // A copy becomes the selection, which a guided brew locks.
                enabled = !(recipeEditIsCopy && pickLock?.recipesLocked == true),
                onClick = onEditRecipe,
            )
        } else {
            QuickControlsPill(onClick = onOpenQuick)
        }
    }
}

/** The "This cup" chip before a block's one [line], and no higher than it: the page under it stays. */
@Composable
private fun HeaderChipLine(line: String?, chip: @Composable () -> Unit) {
    val height = with(LocalDensity.current) { MaterialTheme.typography.bodySmall.lineHeight.toDp() }
    // Clear of the title's descenders.
    Row(Modifier.height(height).offset(y = 2.dp).testTag("header-chip"), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Box(Modifier.wrapContentHeight(unbounded = true)) { chip() }
        line?.let {
            Text(it, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
private fun ProfileBlock(
    active: CremaProfile?,
    chip: (@Composable () -> Unit)?,
    run: coffee.crema.ui.EffectiveBrew,
    preinfS: Double,
    profiles: List<CremaProfile>,
    onSelect: (String) -> Unit,
    recipe: coffee.crema.core.BrewRecipe?,
    recipes: List<coffee.crema.core.BrewRecipe>,
    docRecipe: coffee.crema.ui.DocRecipe?,
    brewDose: coffee.crema.core.BrewDoseView?,
    docRecipes: List<coffee.crema.ui.DocRecipe>,
    recipesInOrder: (List<Any>) -> List<Any>,
    hub: String?,
    hubRun: coffee.crema.core.RecipeRunView?,
    remoteCaption: @Composable () -> Unit,
    onPickRecipe: (String) -> Unit,
    pickLock: coffee.crema.core.BrewPickLock?,
    onOpenRecipes: () -> Unit,
    recipeNotice: @Composable () -> Unit,
    onNewRecipe: () -> Unit,
    onEditRecipe: () -> Unit,
    uploading: Boolean,
    uploadProgress: String?,
    weightUnit: String,
    tempUnit: String,
    onOpenLibrary: () -> Unit,
    onNew: () -> Unit,
    onEdit: () -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    // Box wraps the anchor block + the popup so the Popup positions against the
    // block's bounds (proto: .bh-pop anchored to .bh-anchor at top:100%+8px).
    Box {
        // The block anatomy is the shared CremaHeaderBlock (issue #16 round 4:
        // the History detail renders the SAME component over a shot snapshot).
        val summary = remember(recipe) { recipe?.let(coffee.crema.ui.BrewSelectionRules::summary) }
        if (recipe != null && summary != null) {
            // Manual (§2): "RECIPE · V60", the recipe, dose · water · temp · time.
            CremaHeaderBlock(
                eyebrow = "Recipe · ${coffee.crema.brew.methodLabel(recipe.method)}",
                title = summary.name,
                openTint = open,
                onClick = { open = !open },
                lines = listOf(HeaderBlockLine(summary.withDose(brewDose).headerLine())).filter { chip == null },
                extra = chip?.let { { HeaderChipLine(summary.withDose(brewDose).headerLine(), it) } },
            )
        } else if (docRecipe != null) {
            // Its hand brew's numbers, else its steps (the core's summary).
            val docLine = docRecipe.brewLine(brewDose) ?: docRecipe.stepChain.ifBlank { null }
            CremaHeaderBlock(
                eyebrow = docRecipe.methodName?.let { "Recipe · $it" } ?: "Recipe",
                title = docRecipe.name.ifBlank { "Untitled recipe" },
                openTint = open,
                onClick = { open = !open },
                lines = listOfNotNull(docLine).filter { chip == null }.map { HeaderBlockLine(it) },
                extra = chip?.let { { HeaderChipLine(docLine, it) } },
            )
        } else if (hubRun != null) {
            CremaHeaderBlock(
                eyebrow = "Recipe",
                title = hubRun.recipeName.ifBlank { "Untitled recipe" },
                openTint = open,
                onClick = { open = !open },
                lines = listOf(HeaderBlockLine(listOfNotNull("On $hub", active?.name).joinToString(" · "))).filter { chip == null },
                extra = chip?.let { { HeaderChipLine(listOfNotNull("On $hub", active?.name).joinToString(" · "), it) } },
            )
        } else CremaHeaderBlock(
            eyebrow = "Profile",
            eyebrowTrailing = if (uploading) {
                {
                    Text(
                        uploadProgress?.let { "Uploading… $it" } ?: "Uploading…",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.primary,
                    )
                }
            } else {
                null
            },
            title = active?.name ?: "No profile selected",
            openTint = open,
            onClick = { open = !open },
            lines = buildList {
                if (active != null) {
                    // What the next shot runs: the core's resolved cup (#662).
                    val preinf = Math.round(preinfS)
                    add(
                        HeaderBlockLine(
                            "Pre-inf ${preinf}s · ${formatRatio(run.dose.toFloat(), run.yieldOut.toFloat())} · " +
                                "${formatWeight(run.yieldOut.toFloat(), weightUnit)} · ${formatTemp(run.brewTemp.toFloat(), tempUnit)}",
                        ),
                    )
                    // .bh-spec — "{beverage} · {roast} · {author}".
                    val spec = listOfNotNull(
                        active.beverageType?.replaceFirstChar { it.uppercase() },
                        active.roast?.replaceFirstChar { it.uppercase() },
                        active.author.takeIf { it.isNotBlank() },
                    ).joinToString(" · ")
                    if (spec.isNotBlank()) add(HeaderBlockLine(spec, HeaderLineStyle.Spec))
                    // .bh-tags — custom tags joined " · " (the synthesised "Built-in"
                    // import tag is dropped; rendered only when something remains).
                    val tags = active.tags
                        .filter { it.isNotBlank() && it != "Built-in" }
                        .joinToString(" · ")
                    if (tags.isNotBlank()) add(HeaderBlockLine(tags, HeaderLineStyle.Tags))
                }
            },
        )
        CremaAnchoredPopup(expanded = open, onDismiss = { open = false }) {
            PopCard {
                // Type-to-filter (web HeaderPicker). State lives in the popup
                // content, so closing the picker resets the query. One list,
                // two sections (recipes-unified §5.2): the recipes, then the
                // profiles; the search filters both.
                var query by remember { mutableStateOf("") }
                CremaSearchPill(
                    query = query,
                    onQueryChange = { query = it },
                    placeholder = "Search profiles and recipes…",
                    modifier = Modifier.fillMaxWidth(),
                    compact = true,
                )
                // §4: the sections stay; locked rows are disabled, with why.
                if (pickLock != null) {
                    Text(
                        pickLock.note,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.padding(top = 10.dp).testTag("brew-pick-lock"),
                    )
                }
                // Loaded profile first, then pinned, then store order (shared rank).
                val sorted = rankProfilesForPicker(profiles, active?.id)
                val q = query.trim()
                val shownProfiles = sorted.filter {
                    q.isEmpty() || it.name.contains(q, ignoreCase = true) || it.author.contains(q, ignoreCase = true)
                }
                val shownRecipes = recipes.filter {
                    q.isEmpty() || it.name.contains(q, ignoreCase = true) ||
                        coffee.crema.brew.methodLabel(it.method).contains(q, ignoreCase = true)
                }
                val shownDocs = docRecipes.filter { it.matches(q) }
                if (shownProfiles.isEmpty() && shownRecipes.isEmpty() && shownDocs.isEmpty()) {
                    Text(
                        "No profiles or recipes match “$q”",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(top = 12.dp, bottom = 4.dp),
                    )
                }
                val summaries = remember(recipes) { recipes.associate { it.id to coffee.crema.ui.BrewSelectionRules.summary(it) } }
                if (hub != null) remoteCaption()
                PopList {
                    if (shownRecipes.isNotEmpty() || shownDocs.isNotEmpty()) {
                        PickerSectionHead(if (hub != null) "Recipes · on $hub" else "Recipes", Modifier.testTag("pick-section-recipes"))
                        if (q.isEmpty() && hub == null) recipeNotice()
                    }
                    // A remote's are the hub's, in the order it sent them.
                    val shownRows: List<Any> = shownRecipes + shownDocs
                    (if (hub != null) shownRows else recipesInOrder(shownRows)).forEach { r ->
                        if (r is coffee.crema.core.BrewRecipe) RecipePickRow(
                            recipe = r,
                            summary = summaries[r.id],
                            active = r.id == recipe?.id,
                            enabled = pickLock?.recipesLocked != true,
                            onClick = { open = false; onPickRecipe(r.id) },
                        )
                        if (r is coffee.crema.ui.DocRecipe) DocRecipePickRow(
                            recipe = r,
                            active = r.id == (docRecipe?.id ?: hubRun?.recipeId),
                            enabled = pickLock?.recipesLocked != true,
                            onClick = { open = false; onPickRecipe(r.id) },
                        )
                    }
                    if (shownProfiles.isNotEmpty()) {
                        PickerSectionHead(
                            "Profiles",
                            Modifier.padding(top = if (shownRecipes.isEmpty() && shownDocs.isEmpty()) 0.dp else 8.dp).testTag("pick-section-profiles"),
                        )
                    }
                    shownProfiles.forEach { p ->
                        val isActive = p.id == active?.id
                        PickRow(
                            // In Manual the profile waits for Espresso: no row is "loaded" here.
                            active = isActive && recipe == null && docRecipe == null && hubRun == null,
                            onClick = { open = false; onSelect(p.id) },
                            enabled = pickLock == null,
                            leading = {
                                // 48×32 mini-curve thumbnail (proto .bh-pick-spark).
                                Box(
                                    Modifier
                                        .size(width = 48.dp, height = 32.dp)
                                        .clip(RoundedCornerShape(6.dp))
                                        .background(MaterialTheme.colorScheme.surfaceContainerLowest),
                                ) {
                                    CanvasProfilePreview(
                                        segments = p.segments,
                                        modifier = Modifier.fillMaxSize().padding(2.dp),
                                        compact = true,
                                    )
                                }
                            },
                            name = p.name,
                            // 2nd line = author; blank → Built-in / Custom (proto .bh-pick-meta).
                            meta = p.author.takeIf { it.isNotBlank() }
                                ?: if (p.source == "builtin") "Built-in" else "Custom",
                        )
                    }
                }
                // The foot acts on the mode Brew is in: profiles, or recipes.
                if (recipe != null || docRecipe != null) {
                    PickerFootRow(
                        "recipe",
                        onOpenLibrary = { open = false; onOpenRecipes() },
                        onNew = { open = false; onNewRecipe() },
                        onEdit = { open = false; onEditRecipe() },
                    )
                } else {
                    PickerFootRow(
                        "profile",
                        onOpenLibrary = { open = false; onOpenLibrary() },
                        onNew = { open = false; onNew() },
                        onEdit = { open = false; onEdit() },
                    )
                }
            }
        }
    }
}

@Composable
private fun BeanBlock(
    activeBean: Bean?,
    beans: List<Bean>,
    roasters: List<Roaster>,
    onSelect: (String) -> Unit,
    onOpenLibrary: () -> Unit,
    onNew: () -> Unit,
    onEdit: () -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val roasterNameOf: (Bean) -> String? = { b ->
        b.roasterId?.let { rid -> roasters.firstOrNull { it.id == rid }?.name }
    }
    // With an empty library there is nothing to pick — tapping the block routes
    // straight to Beans (proto/PWA never present a dead end).
    val hasBeans = beans.isNotEmpty()
    Box {
        // .bh-eyebrow-row chip — "Nd off roast" / "Frozen", coloured by
        // freshness band, shown only when a roast date (or freeze) is known.
        val frozen = activeBean?.isFrozen == true
        val daysOff = activeBean?.let { beanDaysOffRoast(it) }
        val freshLabel = when {
            activeBean == null -> null
            frozen -> "Frozen"
            else -> daysOff?.let { "${it}d off roast" }
        }
        // The block anatomy is the shared CremaHeaderBlock (issue #16 round 4).
        // Bounded width so the freshness chip + caret right-justify WITHIN the
        // block (not across the whole header — that ate the QC pill).
        CremaHeaderBlock(
            eyebrow = "Bean",
            eyebrowTrailing = if (freshLabel != null) {
                { CremaFreshnessChip(freshLabel, freshnessColor(frozen, activeBean?.roastLevel?.toInt(), daysOff)) }
            } else {
                null
            },
            title = activeBean?.let { listOfNotNull(roasterNameOf(it), it.name).joinToString(" · ") } ?: "No bean selected",
            caretAtEnd = true,
            openTint = open && hasBeans,
            onClick = { if (hasBeans) open = !open else onOpenLibrary() },
            modifier = Modifier.width(264.dp),
            lines = buildList {
                if (activeBean != null) {
                    // .bh-meta — "{country} · {variety} · {process}".
                    val meta = listOfNotNull(
                        activeBean.origin?.country,
                        activeBean.origin?.variety,
                        activeBean.origin?.processing,
                    ).joinToString(" · ")
                    if (meta.isNotBlank()) add(HeaderBlockLine(meta))
                    // .bh-spec — "{roastBand} · {roastType} · {mix} · Grind {grind}".
                    val spec = listOfNotNull(
                        roastBand(activeBean.roastLevel?.toInt()),
                        activeBean.roastType?.string?.replaceFirstChar { it.uppercase() },
                        activeBean.mix?.string?.replaceFirstChar { it.uppercase() },
                        // The grind and the grinder are the Grinder block's now (#488).
                    ).joinToString(" · ")
                    if (spec.isNotBlank()) add(HeaderBlockLine(spec, HeaderLineStyle.Spec))
                    // .bh-tags — custom tags joined " · ".
                    val tags = activeBean.tags?.filter { it.isNotBlank() }.orEmpty().joinToString(" · ")
                    if (tags.isNotBlank()) add(HeaderBlockLine(tags, HeaderLineStyle.Tags))
                } else {
                    add(
                        HeaderBlockLine(
                            if (hasBeans) "Tap to choose a bag" else "Tap to add your first bag",
                            HeaderLineStyle.Spec,
                        ),
                    )
                }
            },
        )
        CremaAnchoredPopup(expanded = open && hasBeans, onDismiss = { open = false }) {
            PopCard {
                PickerLead("Switch bean")
                var query by remember { mutableStateOf("") }
                CremaSearchPill(
                    query = query,
                    onQueryChange = { query = it },
                    placeholder = "Search beans, origin, notes…",
                    modifier = Modifier.fillMaxWidth().padding(top = 10.dp),
                    compact = true,
                )
                // Loaded bean first, then favourite, then the rest (the core's rank).
                val sorted = rankBeansForPicker(beans.filter { it.archivedAt == null }, activeBean?.id)
                // While searching, the core matcher (issue 62) decides both which
                // bags show and in what order — same query, same answer as the
                // library page. The pinning above is the no-query order.
                val hits = searchBeans(beans, roasters, query)
                val shown = if (hits.active) {
                    sorted.filter { hits.matches(it.id) }.sortedByDescending { hits.score(it.id) }
                } else {
                    sorted
                }
                if (shown.isEmpty()) {
                    Text(
                        "No beans match “$query”",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(top = 12.dp, bottom = 4.dp),
                    )
                }
                PopList {
                    shown.forEach { b ->
                        val isActive = b.id == activeBean?.id
                        val rName = roasterNameOf(b)
                        PickRow(
                            active = isActive,
                            onClick = { open = false; onSelect(b.id) },
                            // Web: the mark is the ROASTER's; a roasterless bag shows "?".
                            leading = { RoasterMarkAvatar(name = rName) },
                            // "roaster · name"; meta = origin (+ roast band if present).
                            name = listOfNotNull(rName, b.name).joinToString(" · "),
                            meta = listOfNotNull(
                                b.origin?.country,
                                b.origin?.processing,
                                roastBand(b.roastLevel?.toInt()),
                            ).joinToString(" · "),
                            favourite = b.favourite == true,
                            linked = b.linkedProfileId != null,
                        )
                    }
                }
                PickerFootRow(
                    "bag",
                    onOpenLibrary = { open = false; onOpenLibrary() },
                    onNew = { open = false; onNew() },
                    onEdit = { open = false; onEdit() },
                )
            }
        }
    }
}

/**
 * The Brew header's Grinder block (#488, boards WideBrew2, WideBrewStar,
 * WideGrindUnsavedRest): eyebrow "Grinder", the active grinder (★ when it's
 * the bag's), "Grind 480 μm" with the unsaved-grind marker, opening a picker
 * of the live grinders with what each has saved for this bag. Shown with one
 * grinder too; "No grinder" with none.
 */
@Composable
private fun GrinderBlock(vm: MainViewModel, ui: coffee.crema.ui.MainUiState, onNav: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    var adding by remember { mutableStateOf(false) }
    val grinder = ui.activeGrinder()
    val bag = ui.activeBag()
    val grindView = ui.brewGrindView()
    val starred = grinder != null && bag?.savedGrind(grinder.id)?.starred == true
    val marker = grindView.marker
    val gate = ui.gate(coffee.crema.settings.Setting.ACTIVE_GRINDER)
    Box {
        CremaHeaderBlock(
            eyebrow = "Grinder",
            title = grinder?.name ?: "No grinder",
            openTint = open,
            onClick = { open = !open },
            titleTrailing = if (starred) {
                { PhIcon("star-fill", sizeDp = 13, tint = MaterialTheme.colorScheme.primary, contentDescription = "this bag's grinder") }
            } else {
                null
            },
            lines = emptyList(),
            extra = {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        // "Grind 480 μm · from grinder" in follow mode (grinder-ble §5.2).
                        ui.grindHeaderText(),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                    )
                    if (marker != null) coffee.crema.ui.components.UnsavedGrindMarker(marker, ui.unsavedGrindExplanation())
                    // "Use ‹grinder›" (§5.4, decision 4): a suggestion, never a switch on its own.
                    ui.followSuggestion()?.let { g ->
                        CremaButton(onClick = { if (gate.editable) vm.setActiveGrinder(g.id) }, variant = CremaButtonVariant.Tonal, label = "Use ${g.name}")
                    }
                }
            },
        )
        CremaAnchoredPopup(expanded = open, onDismiss = { open = false; adding = false }) {
            PopCard {
                PickerLead(listOfNotNull("Your grinders", bag?.name).joinToString(" · "))
                // Follow mode: pause, resume, or use the connected grinder (grinder-ble §5).
                coffee.crema.ui.components.GrinderFollowControls(vm, ui, Modifier.padding(top = 8.dp))
                val lastGrinds = remember(bag?.id, ui.history.version) { bag?.let { vm.lastGrindsForBag(it.id) }.orEmpty() }
                val rows = coffee.crema.ui.grinderPickRows(ui.liveGrinders, bag, lastGrinds)
                PopList {
                    if (rows.isEmpty()) {
                        Text("No grinders yet: add yours to give Brew its grind range.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(4.dp))
                    }
                    rows.forEach { row ->
                        coffee.crema.ui.components.GrinderPickerRow(
                            row = row,
                            active = row.grinder.id == grinder?.id,
                            onClick = { open = false; if (gate.editable) vm.setActiveGrinder(row.grinder.id) },
                        )
                    }
                    if (grinder != null) {
                        coffee.crema.ui.components.GrinderPickerRow(
                            row = coffee.crema.ui.GrinderPickRow(grinder.copy(name = "No grinder"), starred = false, meta = "The default scale, 0–20"),
                            active = false,
                            onClick = { open = false; if (gate.editable) vm.setActiveGrinder(null) },
                        )
                    }
                }
                if (adding) {
                    coffee.crema.ui.components.GrinderAddBox(
                        grinders = ui.grinders,
                        excludeIds = ui.liveGrinders.map { it.id },
                        modifier = Modifier.padding(top = 10.dp),
                        onPick = { pick ->
                            vm.resolveGrinderPick(pick)?.let { vm.setActiveGrinder(it.id) }
                            adding = false
                            open = false
                        },
                    )
                }
                Row(Modifier.fillMaxWidth().padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (bag != null) {
                        CremaButton(onClick = { open = false; vm.startEditBean(bag.id); onNav("bean-edit") }, variant = CremaButtonVariant.Text, label = "Edit this bag's grinds")
                    }
                    Spacer(Modifier.weight(1f))
                    CremaButton(onClick = { open = false; vm.openDevicesTab("grinder"); onNav("scale") }, variant = CremaButtonVariant.Text, label = "Devices")
                    PopFootIcon("plus", "Add a grinder", onClick = { adding = !adding })
                }
            }
        }
    }
}

// ── Header-picker shared bits (proto .bh-pop) ───────────────────────────────

// The bordered popover card (proto .bh-pop): surfaceContainerHigh fill, 1dp
// outline-variant border, 16dp radius, 12dp padding, level-3 shadow, width
// clamped 320–420dp. Sets LocalContentColor to onSurface so the popup never
// inherits a tint from the warm Brew page root.
@Composable
private fun PopCard(content: @Composable ColumnScope.() -> Unit) {
    Surface(
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        tonalElevation = 0.dp,
        shadowElevation = 8.dp,
        contentColor = MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.widthIn(min = 320.dp, max = 420.dp),
    ) {
        Column(Modifier.padding(12.dp), content = content)
    }
}

// The scrolling row list (proto .bh-pop-list): column, 2dp gap, 10dp top margin,
// height-bounded so the LEAD + FOOTER stay fixed while only the rows scroll.
@Composable
private fun PopList(content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = Modifier
            .padding(top = 10.dp)
            .heightIn(max = 300.dp)
            .verticalScroll(rememberScrollState()),
        verticalArrangement = Arrangement.spacedBy(2.dp),
        content = content,
    )
}

// Uppercase section header (proto .bh-pop-lead): 11sp/500, 0.6px tracking.
@Composable
private fun PickerLead(text: String) {
    Text(
        text = text.uppercase(),
        style = MaterialTheme.typography.labelSmall.copy(
            fontSize = 11.sp,
            lineHeight = 16.sp,
            fontWeight = FontWeight.Medium,
            letterSpacing = 0.6.sp,
        ),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

// One picker row (proto .bh-pick): leading 48×32 spark / 32×32 avatar, a name +
// meta text column, and a trailing check only when active. The 10dp-radius
// rounded row sits inside the card's 12dp padding, so the active highlight reads
// as a small inset card (secondaryContainer / onSecondaryContainer) — NOT a
// full-bleed bar. Hover → surfaceContainerHighest (proto .bh-pick:hover).
@Composable
private fun PickRow(
    active: Boolean,
    onClick: () -> Unit,
    leading: @Composable () -> Unit,
    /** False while the picker is locked (brew-modes §4): dimmed, no tap. */
    enabled: Boolean = true,
    name: String,
    meta: String,
    favourite: Boolean = false,
    /** Bean rows: has a linked profile (renders a small link glyph — web .hpick-link). */
    linked: Boolean = false,
) {
    // Active row = the shared copper "selected" wash (the same primary@12% used by
    // the sort/overflow menus + the web .hpick-item.is-active), not a solid neutral
    // card. Name stays onSurface for readability; the wash + copper check mark active.
    val rowColor = MaterialTheme.colorScheme.onSurface
    val metaColor = MaterialTheme.colorScheme.onSurfaceVariant
    Surface(
        onClick = onClick,
        enabled = enabled,
        shape = RoundedCornerShape(10.dp),
        color = if (active) MaterialTheme.colorScheme.primary.copy(alpha = 0.12f) else Color.Transparent,
        contentColor = rowColor,
        modifier = Modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.45f),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            leading()
            // bh-pick-text: name (14sp/500) + meta (12sp/400), both ellipsised.
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
                Text(
                    name,
                    style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp, lineHeight = 18.sp, fontWeight = FontWeight.Medium),
                    color = rowColor,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (meta.isNotBlank()) {
                    Text(
                        meta,
                        style = MaterialTheme.typography.bodySmall.copy(fontSize = 12.sp, lineHeight = 15.sp),
                        color = metaColor,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            // Trailing link glyph, then favourite star (web .hpick-fav), then the
            // active check (proto .bh-pick-check) — web-style, all can coexist.
            if (linked) {
                PhIcon("link", sizeDp = 13, tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.8f))
            }
            if (favourite) {
                PhIcon("star-fill", sizeDp = 14, tint = MaterialTheme.colorScheme.primary)
            }
            if (active) {
                PhIcon("check", sizeDp = 16, tint = MaterialTheme.colorScheme.primary)
            }
        }
    }
}

// Footer action row (proto .bh-pop-footrow): a flexible ghost "Open library"
// (transparent, primary text, outline-variant border) + two 42dp icon buttons
// ("+" new, "✏" edit) on surfaceContainerHighest. All three are 10dp-radius,
// 42dp tall (9dp vertical padding on the 13sp ghost label).
@Composable
private fun PickerFootRow(what: String, onOpenLibrary: () -> Unit, onNew: () -> Unit, onEdit: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // Ghost "Open library" — flex 1, transparent, primary text, 1dp border.
        Row(
            modifier = Modifier
                .weight(1f)
                .height(42.dp)
                .clip(RoundedCornerShape(10.dp))
                .border(1.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(10.dp))
                .clickable(onClick = onOpenLibrary)
                .padding(horizontal = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "Open library",
                style = MaterialTheme.typography.labelLarge.copy(fontSize = 13.sp, fontWeight = FontWeight.Medium),
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier.weight(1f),
                textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        PopFootIcon("plus", "New $what", onNew)
        PopFootIcon("pencil-simple", "Edit $what", onEdit)
    }
}

// 42dp-wide square icon button on the footer row (proto .bh-pop-icon).
@Composable
private fun PopFootIcon(icon: String, label: String, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .width(42.dp)
            .height(42.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.surfaceContainerHighest)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        PhIcon(icon, sizeDp = 16, tint = MaterialTheme.colorScheme.onSurface, contentDescription = label)
    }
}

/** A section of Brew's picker (brew-modes owner revision): ESPRESSO PROFILES, MANUAL RECIPES. */
@Composable
private fun PickerSectionHead(label: String, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().padding(start = 10.dp, top = 4.dp, bottom = 2.dp)) { PickerLead(label) }
}

/** A Manual row: the recipe, with its method, dose, water and time under the name. */
@Composable
private fun RecipePickRow(
    recipe: coffee.crema.core.BrewRecipe,
    summary: coffee.crema.core.RecipeSummary?,
    active: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    PickRow(
        active = active,
        onClick = onClick,
        enabled = enabled,
        leading = {
            coffee.crema.ui.recipes.RecipeIcon(null, recipe.method, sizeDp = 32)
        },
        name = recipe.name,
        meta = listOfNotNull(
            coffee.crema.brew.methodLabel(recipe.method),
            summary?.let { "${it.doseG.roundToInt()} g" },
            summary?.let { "${it.waterG.roundToInt()} g" },
            summary?.estimateLabel()?.let { "~$it" },
        ).joinToString(" · "),
    )
}

/** A Manual row for a recipe with no hand-brew form (#1066): its method, else its steps, under the name. */
@Composable
private fun DocRecipePickRow(recipe: coffee.crema.ui.DocRecipe, active: Boolean, enabled: Boolean, onClick: () -> Unit) {
    PickRow(
        active = active,
        onClick = onClick,
        enabled = enabled,
        leading = {
            coffee.crema.ui.recipes.RecipeIcon(recipe.picked, recipe.methodId, sizeDp = 32)
        },
        name = recipe.name.ifBlank { "Untitled recipe" },
        meta = recipe.pickerMeta,
    )
}

/** Manual's header action in place of Quick Controls: Duplicate to edit, or Edit recipe. */
@Composable
private fun RecipeEditPill(label: String, icon: String, enabled: Boolean, onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(999.dp))
            .border(1.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(999.dp))
            .clickable(enabled = enabled, onClick = onClick)
            .alpha(if (enabled) 1f else 0.45f)
            .padding(horizontal = 18.dp, vertical = 9.dp)
            .testTag("manual-edit-recipe"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        PhIcon(icon, sizeDp = 18, tint = MaterialTheme.colorScheme.onSurface)
        Text(label, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurface)
    }
}

@Composable
private fun QuickControlsPill(onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(999.dp))
            .clickable(onClick = onClick)
            .background(MaterialTheme.colorScheme.secondaryContainer)
            .padding(horizontal = 18.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        PhIcon("sliders-horizontal", sizeDp = 18, tint = MaterialTheme.colorScheme.onSecondaryContainer)
        Text(
            "Quick Controls",
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSecondaryContainer,
        )
    }
}

/** The live chart of the running or last shot. */
@Composable
private fun ShotCurve(vm: MainViewModel, ui: coffee.crema.ui.MainUiState) = Column(Modifier.fillMaxSize()) {
    coffee.crema.ui.components.BehindLabel(vm, ui, wide = true, Modifier.padding(start = 12.dp, end = 12.dp, top = 10.dp))
    EnlargeableChart(Modifier.weight(1f).fillMaxWidth()) { m ->
        val behind by vm.behindShot.collectAsStateWithLifecycle()
        LiveReadouts(vm.live) { live ->
            CanvasShotChart(
                samples = live.shotTelemetry,
                enabledChannels = ui.chartChannels,
                modifier = m.padding(start = 4.dp, end = 8.dp, top = 8.dp, bottom = 4.dp),
                buttonStopAtMs = live.buttonStopAtMs,
                smoothPressure = ui.smoothPressure != false,
                behind = behind,
            )
        }
    }
}

// ── Left column cards ───────────────────────────────────────────────────────

@Composable
private fun TimerCard(
    running: Boolean,
    elapsedMs: Long,
    phase: String?,
    modeLabel: String? = null,
    /** Machine substate ("Heating", "RefillStopped", …) — appended to the idle
     *  eyebrow when informative. The compact foot dropped the "Idle /
     *  Heating" text (issue #35), so this is the substate's surface:
     *  "READY · HEATING" says the machine is still warming on every size. */
    substate: String? = null,
    /** False while a live link has not yet reported a machine state — the
     *  idle eyebrow reads "Syncing…" rather than claiming READY over a link
     *  that hasn't answered (BrewReadiness). */
    stateKnown: Boolean = true,
    /** The time to ready (#671). At rest, while the DE1 heats after a wake,
     *  it replaces "Ready · Heating": its eyebrow, its readout, a 4 dp bar,
     *  and "Warmed up in m:ss" for a minute after Ready. */
    ttr: TimeToReadyView? = null,
    /** When [ttr] came: its seconds count from here (#1485). */
    ttrFromWallMs: Long? = null,
    tempUnit: String = "C",
) {
    val tick = if (!running && modeLabel == null && stateKnown) rememberTtrTick(ttr, ttrFromWallMs) else null
    if (tick != null) {
        TimeToReadyCard(tick.view, tick.copy, tempUnit)
        return
    }
    val totalSec = elapsedMs / 1000.0
    val mm = (totalSec / 60).toInt()
    val ss = (totalSec % 60).toInt()
    val tenth = ((totalSec % 1) * 10).toInt()
    // "Ready"/"NoState"/"Idle" add nothing over the READY eyebrow itself;
    // anything else (Heating, Stabilising, Refill stopped…) is worth surfacing.
    val informativeSub = substate?.takeIf {
        it.isNotBlank() && it != "Ready" && it != "NoState" && it != "Idle" && it != "Unknown"
    }?.let(::substateLabel)
    val step = when {
        modeLabel != null -> modeLabel
        !running && !stateKnown -> "Syncing…"
        !running && machineNotReady(substate) != null -> machineNotReady(substate).orEmpty()
        !running -> if (informativeSub != null) "Ready · $informativeSub" else "Ready"
        else -> phaseStepLabel(phase)
    }
    CremaCard(Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier.fillMaxWidth().height(86.dp).padding(horizontal = 16.dp, vertical = 6.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            Eyebrow(step)
            // Proto .brew-timer-val: main mono value + the orange ".N" frac share
            // ONE text baseline (display:flex; align-items:baseline). alignByBaseline()
            // on both children is the only reliable Row baseline-align in Compose, so
            // the frac no longer sits low/misaligned against the main readout.
            Row {
                Text(
                    fmt("%02d:%02d", mm, ss),
                    style = CremaTheme.readout.readoutMd.copy(fontSize = 44.sp, lineHeight = 48.sp),
                    color = MaterialTheme.colorScheme.onSurface,
                    modifier = Modifier.alignByBaseline(),
                )
                Text(
                    ".$tenth",
                    style = CremaTheme.readout.readoutSm.copy(fontSize = 20.sp, lineHeight = 24.sp),
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.alignByBaseline(),
                )
            }
        }
    }
}

/** [TimerCard] while the DE1 heats after a wake, and for a while after Ready (#671, #1486). */
@Composable
private fun TimeToReadyCard(ttr: TimeToReadyView, copy: TtrCopy, tempUnit: String) {
    CremaCard(Modifier.fillMaxWidth().testTag(TTR_CARD_TAG)) {
        Column(
            modifier = Modifier.fillMaxWidth().height(86.dp).padding(horizontal = 16.dp, vertical = 6.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            Eyebrow(copy.eyebrow)
            // The value, else the temperatures ("Heating" with no estimate),
            // else the word itself ("Almost ready", "Ready").
            val readout = copy.value.ifEmpty {
                (if (copy.showTemps) ttrTemps(ttr, tempUnit) else null) ?: ""
            }
            if (readout.isNotEmpty()) {
                Text(
                    readout,
                    style = CremaTheme.readout.readoutMd.copy(fontSize = 34.sp, lineHeight = 38.sp),
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    // Each second would be too much to hear.
                    modifier = Modifier.ttrSpoken(copy),
                )
            }
            val progress = ttr.progress
            val warmed = ttrWarmed(ttr, copy, tempUnit)
            when {
                warmed.isNotEmpty() -> Text(
                    warmed,
                    textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                progress != null && (copy.hasEta || ttr.status == TtrStatus.AlmostReady) ->
                    TtrBar(progress, Modifier.padding(top = 6.dp))
            }
        }
    }
}

@Composable
private fun RatioCard(ratio: String, note: String?) {
    CremaCard(Modifier.fillMaxWidth()) {
        // proto .brew-ratio padding: 5px vertical / 16px horizontal (compact).
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 5.dp)) {
            Eyebrow("Ratio")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    ratio,
                    style = CremaTheme.readout.readoutSm.copy(fontSize = 24.sp, lineHeight = 28.sp),
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.alignByBaseline(),
                )
                if (note != null) {
                    Text(
                        note,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.75f),
                        modifier = Modifier.alignByBaseline(),
                    )
                }
            }
        }
    }
}

/**
 * The Phase card's stand-in while a service mode runs. Steam / hot water /
 * flush run no profile, so the phase list has nothing to say — the slot
 * otherwise sits on "Idle" above a static segment track for the whole mode.
 * Handing it to the mode costs no vertical space, which is the point: a header
 * banner would have taken ~55dp off the chart, and a 7" tablet in landscape is
 * 600dp tall with none to give (geota/crema#57).
 *
 * Built from the Stop-conditions row idiom — 16dp glyph, `labelLarge` name,
 * 15sp/10sp value, [StatBar] — because that card sits directly beneath this
 * one and the two read as a pair. It is deliberately NOT a copy of the phone's
 * `ModeStatusBanner`: the TimerCard above already leads with the mode name and
 * its clock, and the retargeted temperature card carries the live reading, so
 * progress against the firmware timeout is the only thing the tablet had
 * nowhere to put.
 */
@Composable
private fun ModeCard(
    label: String,
    icon: String,
    elapsedMs: Long,
    targetS: Float,
    target: Measurement,
    color: Color,
    modifier: Modifier = Modifier,
    /** Hot water: how much is in, of what was asked for, in place of the time. */
    water: WaterPourText? = null,
) {
    val elapsedS = elapsedMs / 1000f
    CremaCard(modifier.fillMaxWidth()) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            Eyebrow("Mode")
            Row(verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                    PhIcon(icon, sizeDp = 16, tint = color)
                    Text(label, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (water == null) CremaValueUnit(
                    fmt("%.1f / %.0f", elapsedS, targetS), "s",
                    valueSize = 15.sp, unitSize = 10.sp,
                    valueColor = MaterialTheme.colorScheme.onSurfaceVariant,
                ) else water.time?.let { CremaValueUnit(it.substringBefore(' '), it.substringAfter(' '), valueSize = 15.sp, unitSize = 10.sp, valueColor = MaterialTheme.colorScheme.onSurfaceVariant) }
            }
            if (water != null) {
                coffee.crema.ui.brewlog.Figure(coffee.crema.ui.brewlog.LeadFigure(water.number, water.unit, water.of, water.about), tag = "water-amount")
                water.fraction?.let { StatBar(fraction = it, color = color) }
                coffee.crema.ui.components.WaterPourLines(water)
                return@Column
            }
            StatBar(fraction = if (targetS > 0f) elapsedS / targetS else 0f, color = color)
            // The mode's fixed target, unlabelled and right-aligned under the
            // live value it is the ceiling for. "Target" spelled out earned
            // nothing: the number sits directly beneath `elapsed / total` in a
            // card headed by the mode, which is all the context it needs.
            Row(verticalAlignment = Alignment.CenterVertically) {
                Spacer(Modifier.weight(1f))
                CremaValueUnit(
                    target.value, target.unit,
                    valueSize = 15.sp, unitSize = 10.sp,
                    valueColor = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
internal fun PhaseCard(
    active: CremaProfile?,
    running: Boolean,
    frame: Int,
    /** The shot's steps so far, from the core. */
    steps: List<ShotStep>,
    phase: String?,
    modifier: Modifier = Modifier,
) {
    val segments = active?.segments ?: emptyList()
    val activeIdx = if (running) frame.coerceIn(0, max(0, segments.lastIndex)) else -1
    val listState = rememberLazyListState()
    // Auto-advance: while a shot runs, keep the active frame centred in the list
    // (web PhaseIndicatorCard's scrollTo-centre $effect).
    LaunchedEffect(activeIdx, running) {
        if (running && activeIdx >= 0) {
            val info = listState.layoutInfo
            val visible = info.visibleItemsInfo.firstOrNull { it.index == activeIdx }
            if (visible != null) {
                val vpCenter = (info.viewportStartOffset + info.viewportEndOffset) / 2f
                val itemCenter = visible.offset + visible.size / 2f
                listState.animateScrollBy(itemCenter - vpCenter)
            } else {
                listState.animateScrollToItem(activeIdx)
            }
        }
    }
    CremaCard(modifier.fillMaxWidth()) {
        Column(
            Modifier.fillMaxSize().padding(horizontal = 14.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                Eyebrow("Phase")
                Text(
                    if (running) phaseStepLabel(phase) else "Idle",
                    style = MaterialTheme.typography.titleLarge.copy(fontSize = 18.sp, lineHeight = 24.sp),
                    color = MaterialTheme.colorScheme.primary,
                )
            }
            if (segments.isEmpty()) {
                Text(
                    "No profile",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                // Proportional segment track (fill ∝ duration).
                Row(
                    Modifier.fillMaxWidth().height(8.dp),
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    segments.forEachIndexed { i, seg ->
                        val fillFrac = if (i <= activeIdx) 1f else 0f
                        val fillColor = if (i == activeIdx) MaterialTheme.colorScheme.primary
                        else MaterialTheme.colorScheme.primary.copy(alpha = 0.5f)
                        Box(
                            Modifier
                                .weight(max(0.01f, seg.time))
                                .fillMaxHeight()
                                .clip(RoundedCornerShape(999.dp))
                                .background(MaterialTheme.colorScheme.surfaceContainerHighest),
                        ) {
                            Box(
                                Modifier
                                    .fillMaxWidth(fillFrac)
                                    .fillMaxHeight()
                                    .clip(RoundedCornerShape(999.dp))
                                    .background(fillColor),
                            )
                        }
                    }
                }
                // Per-segment rows — internally scrollable with a top/bottom fade
                // (web .crema-phase-list mask-image) so a long profile never pushes
                // the rest of the column off-screen, plus auto-advance above.
                val density = LocalDensity.current
                LazyColumn(
                    state = listState,
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
                        .drawWithContent {
                            drawContent()
                            val h = size.height
                            if (h <= 0f) return@drawWithContent
                            val fade = (with(density) { 16.dp.toPx() } / h).coerceIn(0f, 0.45f)
                            drawRect(
                                brush = Brush.verticalGradient(
                                    0f to (if (listState.canScrollBackward) Color.Transparent else Color.Black),
                                    fade to Color.Black,
                                    1f - fade to Color.Black,
                                    1f to (if (listState.canScrollForward) Color.Transparent else Color.Black),
                                ),
                                blendMode = BlendMode.DstIn,
                            )
                        },
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                    contentPadding = PaddingValues(vertical = 2.dp),
                ) {
                    itemsIndexed(segments) { i, seg ->
                        PhaseRow(
                            seg = seg,
                            isActive = i == activeIdx,
                            isPast = i < activeIdx,
                            ended = if (i < activeIdx) steps.firstOrNull { it.step.toInt() == i && !it.running } else null,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun PhaseRow(
    seg: coffee.crema.profiles.ProfileSegment,
    isActive: Boolean,
    isPast: Boolean,
    /** What the core says of it, once it is over. */
    ended: ShotStep?,
) {
    val tel = CremaTheme.telemetry
    // A finished row recedes in its name and frame; its result stays readable.
    val dim = if (isPast) 0.78f else 1f
    val border = if (isActive) MaterialTheme.colorScheme.primary.copy(alpha = 0.45f)
    else MaterialTheme.colorScheme.outlineVariant.let { it.copy(alpha = it.alpha * dim) }
    val bg = if (isActive) MaterialTheme.colorScheme.primary.copy(alpha = 0.10f) else Color.Transparent
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(bg)
            .border(1.dp, border, RoundedCornerShape(8.dp))
            .padding(horizontal = 10.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            seg.name.ifBlank { "Frame" },
            modifier = Modifier.weight(1f).alpha(dim),
            style = MaterialTheme.typography.labelSmall,
            color = if (isActive) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
            fontWeight = if (isActive) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        // What a coming frame waits for, or what ended a finished one.
        if (ended == null) seg.exit?.metric?.let { metric ->
            val (icon, color) = when (metric) {
                ExitMetric.Pressure -> "gauge" to tel.pressure
                ExitMetric.Flow -> "drop" to tel.flow
            }
            PhIcon(icon, sizeDp = 14, tint = color.copy(alpha = color.alpha * dim))
        }
        Text(
            ended?.brief ?: phaseTime(seg.time),
            style = CremaTheme.readout.readoutSm.copy(fontSize = 12.sp, lineHeight = 15.sp),
            color = ended?.tint?.textColor(tel, MaterialTheme.colorScheme.surface) ?: MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
        )
    }
}

@Composable
private fun LimitsCard(
    /** The core's answer to "what will stop this shot" — armed targets during
     *  a shot, the prospective picture between them. Null until the core has
     *  reported once. */
    stopTargets: StopTargetsView?,
    /** False on a remote before the hub's first snapshot: the targets above
     *  come from this device's own settings, so they show as "—". */
    targetsKnown: Boolean,
    // Narrow, stable params (review #43d / deferred #37) — taking the whole
    // MainUiState made this card re-execute on every telemetry tick even
    // while idle; with only the fields it renders, Compose skips it unless
    // one of THESE changed.
    scaleWeightG: Float?,
    shotVolume: Float?,
    shotElapsedMs: Long,
    weightUnit: String,
    volumeUnit: String,
) {
    val tel = CremaTheme.telemetry
    // Floor at 0: a post-stop cup-lift would otherwise read crazy-negative.
    val weightG = scaleWeightG?.coerceAtLeast(0f)
    val timeColor = MaterialTheme.colorScheme.primary
    // Every row comes from the core's projection. The card used to compose
    // these from the ACTIVE PROFILE and re-run the demotion rule over its own
    // inputs — same rule as the core, different inputs — so it could promise a
    // yield target the core had never armed. That is exactly what it did in
    // geota/crema#56: a confident "Yield 0.0 / 36.0 g" while the core's weight
    // leg was None and nothing stopped the shot at all.
    if (!targetsKnown) {
        CremaCard(Modifier.fillMaxWidth()) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                Eyebrow("Stop conditions")
                Eyebrow("\u00b7 $UNKNOWN_VALUE")
            }
        }
        return
    }
    val rows = buildList {
        stopTargets?.weightG?.let { target ->
            // Unit-aware (issue 44): live + target convert to the chosen weight unit;
            // the progress fraction stays canonical (ratio is unit-independent).
            val liveW = convertWeight(weightG, weightUnit)
            val targetW = convertWeight(target, weightUnit)
            add(LimitRow("Yield", "scales", tel.weight, weightG, target, liveW.value, targetW.value, targetW.unit))
        }
        // A target the user configured that CANNOT fire — the scale dropped, or
        // the cup was never tared. Keep the row rather than letting it vanish:
        // a row disappearing mid-session reads as a glitch, and silently losing
        // stop-at-weight when a scale drops is issue #29's original complaint.
        // Greyed, with the reason, and no progress bar — it is not tracking
        // anything.
        if (stopTargets?.weightG == null && stopTargets?.weightConfiguredG != null) {
            val targetW = convertWeight(stopTargets.weightConfiguredG, weightUnit)
            add(
                LimitRow(
                    "Yield", "scales", MaterialTheme.colorScheme.onSurfaceVariant,
                    null, stopTargets.weightConfiguredG,
                    "\u2014", targetW.value, targetW.unit,
                    stopTargets.weightBlockedLabel,
                ),
            )
        }
        stopTargets?.volumeMl?.let { target ->
            val liveV = convertVolume(shotVolume ?: 0f, volumeUnit)
            val targetV = convertVolume(target, volumeUnit)
            add(LimitRow("Volume", "drop-half", tel.flow, shotVolume ?: 0f, target, liveV.value, targetV.value, targetV.unit))
        }
        stopTargets?.maxTimeS?.let { target ->
            val liveS = fmt("%.0f", shotElapsedMs / 1000f)
            val targetS = fmt("%.0f", target)
            add(LimitRow("Time", "timer", timeColor, shotElapsedMs / 1000f, target, liveS, targetS, "s"))
        }
    }
    // Nothing armed is a REAL state and the most important thing this card can
    // say — a shot that will run until the machine's own profile limits end it.
    // Silently rendering nothing (the old behaviour when no rows resolved) is
    // what made #56 invisible from the Brew screen.
    if (rows.isEmpty()) {
        if (stopTargets?.none != true) return
        // Nothing armed is a REAL state: the shot will run until the machine's
        // own profile limits end it. Say so in the eyebrow itself rather than
        // as a row — this sits on the idle screen indefinitely, and anything
        // wordier gets tuned out within a week, which would make it useless
        // exactly when it matters. Hiding the card instead was the pre-fix
        // behaviour, and an absent card reads as "fine": that is how
        // geota/crema#56 stayed invisible from the Brew screen for three days.
        CremaCard(Modifier.fillMaxWidth()) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                // The label is the weighted child, so on a starved 7" column
                // Eyebrow's clip eats the LABEL's tail — never the warning.
                Eyebrow("Stop conditions", Modifier.weight(1f, fill = false))
                // Neutral separator, matching the card title's own "·" idiom —
                // the amber begins at the glyph, so the warning reads as one
                // unit rather than colouring the whole line.
                Eyebrow("\u00b7")
                val warn = Color(0xFFDBA764)
                // Sized to the 10.5sp eyebrow rather than the 16dp row icons —
                // it should read as part of the label, not as a row of its own.
                PhIcon("warning", sizeDp = 13, tint = warn)
                Eyebrow("None", color = warn)
            }
        }
        return
    }
    CremaCard(Modifier.fillMaxWidth()) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 6.dp),
            verticalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            Eyebrow("Stop conditions")
            rows.forEach { LimitRowView(it) }
        }
    }
}

private data class LimitRow(
    val label: String,
    val icon: String,
    val color: Color,
    /** Canonical live / target — drive the progress fraction (unit-independent). */
    val live: Float?,
    val target: Float,
    /** Pre-formatted display values in the user's unit (issue 44): "12.0", "36.0", or "—". */
    val liveStr: String,
    val targetStr: String,
    /** The display unit label ("g"/"oz", "ml"/"fl oz", "s"). */
    val unit: String,
    /** Reason this guard cannot fire (e.g. "no scale"); null when it can. A
     *  noted row renders greyed with no progress bar — it tracks nothing. */
    val note: String? = null,
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun LimitRowView(row: LimitRow) {
    val frac = if (row.target > 0f && row.live != null) (row.live / row.target).coerceIn(0f, 1f) else 0f
    Column(verticalArrangement = Arrangement.spacedBy(5.dp), modifier = Modifier.padding(vertical = 4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                PhIcon(row.icon, sizeDp = 16, tint = row.color)
                Text(row.label, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                // A guard that cannot fire is flagged inline rather than
                // explained underneath — the reason ("no scale") is a detail,
                // the fact that this target will NOT stop the shot is not.
                // Carried as the icon's content description so the reason
                // survives for a screen reader.
                row.note?.let { why ->
                    // Long-press (or hover, with a mouse) reveals the reason.
                    // The glyph carries the urgent half — "this will not stop
                    // your shot" — and the tooltip carries the diagnostic half
                    // without spending a line on it. Also the content
                    // description, so a screen reader gets the reason too.
                    TooltipBox(
                        positionProvider = TooltipDefaults.rememberPlainTooltipPositionProvider(),
                        tooltip = { PlainTooltip { Text(why) } },
                        state = rememberTooltipState(),
                    ) {
                        PhIcon(
                            "warning", sizeDp = 14, tint = Color(0xFFDBA764),
                            modifier = Modifier.semantics { contentDescription = why },
                        )
                    }
                }
            }
            // Web MaxStopConditionsCard: a null live (no scale weight yet) renders "—",
            // never a fake "0.0" — the value is unknown, not zero. Both parts are
            // pre-formatted in the user's unit (issue 44). The unit gets the
            // shared value+unit treatment (faint, smaller, baseline, spaced)
            // instead of riding the target at full strength.
            CremaValueUnit(
                "${row.liveStr} / ${row.targetStr}", row.unit,
                valueSize = 15.sp, unitSize = 10.sp,
                valueColor = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        // The bar still renders for a blocked guard, empty and in the row's own
        // muted colour: it keeps the stack's vertical rhythm when a blocked row
        // sits beside live ones, and the inline warning already says this one
        // is not tracking anything.
        StatBar(fraction = frac, color = row.color)
    }
}

// Last shot summary (web LastShotCard.svelte: a 3-col grid of 5 stats). Tapping
// opens the matching shot in History. Shown after a shot finishes until the next
// one starts.
@Composable
private fun LastShotCard(
    last: coffee.crema.ui.LastShot,
    dose: Float,
    weightUnit: String,
    tempUnit: String,
    pressureUnit: String,
    /** What ended the shot — the attribution used to be a gold ring on the
     *  live stop-conditions card, but historical info belongs on the
     *  historical card (user direction, all shells). */
    stopReason: StopReason?,
    onClick: () -> Unit,
) {
    val yieldG = last.yieldG
    val ratio = formatRatio(dose, yieldG)
    val yield_ = convertWeight(yieldG, weightUnit)
    val peakP = convertPressure(last.peakPressure, pressureUnit)
    val peakT = convertTemp(last.peakTemp, tempUnit)
    CremaCard(Modifier.fillMaxWidth().clickable(onClick = onClick)) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            // "Last shot · N min ago" eyebrow + a chevron hinting the tap-through.
            val minute = coffee.crema.ui.rememberMinuteBucket()
            val ago = last.completedAtMs.takeIf { it > 0L }?.let {
                coffee.crema.ui.relativeAgo(it, minute)
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                Eyebrow(if (ago != null) "Last shot · $ago" else "Last shot")
                PhIcon("caret-right", sizeDp = 13, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            // 5 stats in a 3-col grid (Time · Yield · Ratio / Peak · Peak temp), the
            // web .ls-grid order. Float? guarded before %f (never pass an Int).
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                LastShotStat("Time", fmt("%.1f", last.durationMs / 1000.0), "s", Modifier.weight(1f))
                LastShotStat("Yield", yield_.value, yieldG?.let { yield_.unit }, Modifier.weight(1f))
                LastShotStat("Ratio", ratio, null, Modifier.weight(1f))
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                LastShotStat("Peak", peakP.value, last.peakPressure?.let { peakP.unit }, Modifier.weight(1f))
                LastShotStat("Peak temp", peakT.value, last.peakTemp?.let { peakT.unit }, Modifier.weight(1f))
                // Icon only (user direction) — the SAME icon the condition
                // wears on the stop-conditions rows; a dash when unclassified.
                val si = stopIcon(stopReason)
                LastShotStat("Stopped", stopText(stopReason), null, Modifier.weight(1f), icon = si)
            }
        }
    }
}

@Composable
private fun LastShotStat(
    label: String,
    value: String,
    unit: String?,
    modifier: Modifier = Modifier,
    /** Optional leading icon before the value (the Stopped attribution). */
    icon: String? = null,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        val labelText: @Composable () -> Unit = {
            Text(
                label.uppercase(),
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp, fontWeight = FontWeight.Bold, letterSpacing = 0.3.sp),
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.45f),
                maxLines = 1,
            )
        }
        if (icon != null) {
            // Icon-only stat (Stopped): the lone glyph centres under its
            // label — an inner wrap-content column so the label itself keeps
            // the shared left edge with the neighbouring cells. Value-sized
            // (16 dp ≈ the 15 sp numerals) so it reads at the same weight.
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(2.dp)) {
                labelText()
                PhIcon(icon, sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        } else {
            labelText()
            CremaValueUnit(value, unit, valueSize = 15.sp, unitSize = 10.sp)
        }
    }
}

// ── Right column ────────────────────────────────────────────────────────────

@Composable
private fun ChannelsRow(
    ui: coffee.crema.ui.MainUiState,
    live: LiveTelemetry,
    active: CremaProfile?,
    /** Non-null makes the weight card tappable — tap = tare (issue #37). */
    onTareScale: (() -> Unit)? = null,
    /** Tares the dose scale while the weight chip shows it (#665). */
    onTareDose: (() -> Unit)? = null,
    /** The vessel on the shown scale (#670): its chip, the picker, what's in it. */
    onChip: ((ScaleRole, VesselReadout) -> Unit)? = null,
    onHold: ((ScaleRole) -> Unit)? = null,
    /** On a recipe's page: nothing here tares or picks a container. */
    readOnly: Boolean = false,
    onLedger: ((ScaleRole) -> Unit)? = null,
    /** From this width they stand in one row. */
    fourFrom: androidx.compose.ui.unit.Dp = 760.dp,
    /** The flow calibration chip (#674), in the Flow card's label row. */
    flowChip: @Composable () -> Unit = {},
) {
    val tel = CremaTheme.telemetry
    val resist = live.resistanceWeight ?: live.resistance
    val resistUnit = if (live.resistanceWeight != null) "bar·s²/g²" else "bar·s²/ml²"
    // Unit-aware readouts (issue 44): pressure / temp / weight / volume route
    // through the canonical→display converters; flow (ml/s, g/s) and resistance
    // are not user-toggled dimensions, so they stay as-is.
    val pressure = convertPressure(live.pressure, ui.pressureUnit)
    val water = convertVolume(live.dispensedVolume, ui.volumeUnit)
    val coffeeTemp = convertTemp(live.headTemp, ui.tempUnit)
    val mixTempM = convertTemp(live.mixTemp, ui.tempUnit)
    // The scale's weight, or with none the flow estimate, marked as one.
    val weight = live.weightReadout(ui.weightUnit)
    // The four telemetry cards as modifier-parameterised slots, so the same set
    // renders 4-across on a wide tablet (10") OR 2×2 on a narrow one (7"), where
    // four dual-value cards would starve each column and clip the labels/values.
    // Named card slots instead of a per-frame List<@Composable> of capturing
    // lambdas (review #37) — this row recomposes at telemetry rate, and the
    // list + four closures were reallocated every frame.
    val pressureCard: @Composable (Modifier) -> Unit = { m ->
        ChannelCard(
            m, primLabel = "Pressure", primIcon = "gauge", primColor = tel.pressure,
            primValue = pressure.value, primUnit = pressure.unit,
            secLabel = "Resistance", secColor = tel.pressure2,
            secValue = fmt(resist, 2), secUnit = resistUnit,
        )
    }
    // Cards group by channel, as the chart's colour pairs and legend toggles do:
    // Flow carries machine flow plus dispensed volume (the flow colours), Weight
    // carries scale weight plus scale flow (the weight colours). This replaces
    // #92's flow-beside-flow pairing.
    val flowCard: @Composable (Modifier) -> Unit = { m ->
        ChannelCard(
            m, primLabel = "Flow", primIcon = "drop", primColor = tel.flow,
            primValue = fmt(live.flow), primUnit = "ml/s",
            secLabel = "Volume", secColor = tel.flow2,
            secValue = water.value, secUnit = water.unit,
            primExtra = flowChip,
        )
    }
    // The temperature card follows the running mode (geota/crema#57). During a
    // steam or hot-water session the group temperature is not what the user is
    // watching, and it was occupying the card while the number that mattered
    // sat in the foot as a 13sp meta. The displaced channel is DEMOTED to the
    // secondary rather than dropped — the group temp still tells you whether
    // the machine is ready for the next shot. Only the LABEL moves: the
    // thermometer and the temperature colour identify the channel, and this is
    // the temperature card in every mode, so swapping the glyph or the tint
    // made it read as a different card appearing rather than the same one
    // retargeting. The word alone is what stops "Coffee 150°".
    val steamTempM = convertTemp(live.steamTemp, ui.tempUnit)
    val modeTargets = rememberModeTargets(ui)
    val tempCard: @Composable (Modifier) -> Unit = { m ->
        when (ui.machineStateName) {
            MachineState.Steam -> ChannelCard(
                m, primLabel = "Steam", primIcon = "thermometer", primColor = tel.temp,
                primValue = steamTempM.value, primUnit = steamTempM.unit,
                secLabel = "Coffee", secColor = tel.temp2,
                secValue = coffeeTemp.value, secUnit = coffeeTemp.unit,
                target = "target ${formatTemp(modeTargets.steamTempC, ui.tempUnit)}",
            )
            // Hot water shows the MIX reading — the blended water the DE1
            // actually delivers — promoted from its usual secondary slot. No
            // new channel, so no claim about which heater feeds the tap.
            MachineState.HotWater -> ChannelCard(
                m, primLabel = "Water", primIcon = "thermometer", primColor = tel.temp,
                primValue = mixTempM.value, primUnit = mixTempM.unit,
                secLabel = "Coffee", secColor = tel.temp2,
                secValue = coffeeTemp.value, secUnit = coffeeTemp.unit,
                target = "target ${formatTemp(modeTargets.hotWaterTempC, ui.tempUnit)}",
            )
            // Espresso and Flush are both group-path: Coffee stays primary.
            else -> ChannelCard(
                m, primLabel = "Coffee", primIcon = "thermometer", primColor = tel.temp,
                primValue = coffeeTemp.value, primUnit = coffeeTemp.unit,
                secLabel = "Water", secColor = tel.temp2,
                secValue = mixTempM.value, secUnit = mixTempM.unit,
                target = active?.let { "target ${formatTemp(it.brewTemp, ui.tempUnit)}" },
            )
        }
    }
    // The one weight chip (#665, Option A): the dose scale until the shot,
    // the cup during it and its result after; today's tile with one scale.
    val cupVessel = rememberVessel(ui, live, ScaleRole.Cup, readOnly)
    val doseVessel = rememberVessel(ui, live, ScaleRole.Dose, readOnly)
    val chip = coffee.crema.ui.weightChip(
        ui.weightChipInput(live, yieldG = ui.resolvedCup?.yieldG?.value ?: active?.yieldOut, noTare = doseVessel?.doseLine != null),
    )
    val weightCard: @Composable (Modifier) -> Unit = { m ->
        if (chip.scale == coffee.crema.ui.ChipScale.DOSE) {
            val dose = convertWeight(chip.valueG?.coerceAtLeast(0f), ui.weightUnit)
            // A step's own measure, else the dose as ever; its note already says "no tare needed".
            val step = doseVessel?.takeIf { it.progress != null }
            ChannelCard(
                m, primLabel = chip.label, primIcon = "scales", primColor = tel.weight,
                primValue = step?.number ?: dose.value, primUnit = step?.unit ?: dose.unit,
                secLabel = null, secColor = tel.weight2, secValue = "", secUnit = "",
                target = chip.sub,
                onTap = onTareDose,
                onHold = onHold?.takeIf { ui.scaleUp(ScaleRole.Dose) }?.let { hold -> { hold(ScaleRole.Dose) } },
                primExtra = {
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                        if (onChip != null) doseVessel?.let { VesselChip(it, { onChip(ScaleRole.Dose, it) }.takeIf { _ -> ui.picksVessels }, Modifier.weight(1f, fill = false), small = true) }
                        if (chip.weighed) coffee.crema.ui.components.DoseStepperBadge("weighed")
                    }
                },
                line = doseVessel?.takeIf { it.progress != null || it.warns || it.muted }?.let { v ->
                    { VesselLine(v, onLedger?.let { open -> { open(ScaleRole.Dose) } }, lead = chip.sub) }
                },
            )
        } else {
            val running = ui.machineStateName == MachineState.Espresso
            val tile = ui.tileVessel(cupVessel)
            val target = active?.let { "target ${formatWeight(it.yieldOut, ui.weightUnit)}" }
            ChannelCard(
                m, primLabel = chip.label, primIcon = "scales", primColor = tel.weight,
                primValue = tile?.number ?: weight.value, primUnit = tile?.unit ?: weight.unit,
                secLabel = "Flow", secColor = tel.weight2,
                secValue = fmt(live.scaleFlowGPerS), secUnit = "g/s",
                target = chip.sub ?: target,
                onTap = onTareScale,
                onHold = onHold?.takeIf { onTareScale != null }?.let { hold -> { hold(ScaleRole.Cup) } },
                primExtra = { if (onChip != null) cupVessel?.let { VesselChip(it, { onChip(ScaleRole.Cup, it) }.takeIf { _ -> ui.picksVessels }, small = true) } },
                line = cupVessel?.let { v ->
                    { VesselLine(v, onLedger?.let { open -> { open(ScaleRole.Cup) } }, lead = chip.sub ?: target.takeIf { running }) }
                },
                dimmed = tile?.let { it.muted && it.unit.endsWith("held") } == true,
            )
        }
    }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        if (maxWidth < fourFrom) {
            // 2×2 grid — each card gets ~half the width, enough for dual values.
            // 94dp (not the wide band's 86): the temp/weight cards carry a
            // third "target …" line that clipped at 86 on ~8" tablets
            // (issue #35, the 1340×800 report).
            Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
                Row(Modifier.fillMaxWidth().height(94.dp), horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                    pressureCard(Modifier.weight(1f).fillMaxHeight()); flowCard(Modifier.weight(1f).fillMaxHeight())
                }
                Row(Modifier.fillMaxWidth().height(94.dp), horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                    tempCard(Modifier.weight(1f).fillMaxHeight()); weightCard(Modifier.weight(1f).fillMaxHeight())
                }
            }
        } else {
            // Wide tablet: slim 4-across band. Same 94dp as the 2×2 grid — the
            // temp/weight cards carry the third "target …" line either way, and
            // at 86dp it survived only at 320dpi rounding (clipped at a standard
            // 10" tablet's 240dpi — issue #35 follow-up).
            Row(Modifier.fillMaxWidth().height(94.dp), horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                pressureCard(Modifier.weight(1f).fillMaxHeight())
                flowCard(Modifier.weight(1f).fillMaxHeight())
                tempCard(Modifier.weight(1f).fillMaxHeight())
                weightCard(Modifier.weight(1f).fillMaxHeight())
            }
        }
    }
}

@Composable
internal fun ChannelCard(
    modifier: Modifier,
    primLabel: String, primIcon: String, primColor: Color, primValue: String, primUnit: String,
    /** Null: no secondary reading (the weight chip on the dose scale, #665). */
    secLabel: String?, secColor: Color, secValue: String, secUnit: String,
    target: String? = null,
    /** Non-null = the whole card is tappable (weight card → tare, issue #37). */
    onTap: (() -> Unit)? = null,
    /** At the end of the primary label row (the flow calibration chip). */
    primExtra: @Composable () -> Unit = {},
    /** A long press on a tappable card (the container picker, #670). */
    onHold: (() -> Unit)? = null,
    /** In place of [target], across the card (the vessel line, #670). The card is then one
     *  column: the label and chip, the numbers, this. */
    line: (@Composable () -> Unit)? = null,
    /** The value isn't live: greyed (a lifted vessel's). */
    dimmed: Boolean = false,
) {
    // Clip before clickable so the tap ripple honours the card's rounded shape.
    val tap = if (onTap == null) Modifier else Modifier.clip(MaterialTheme.shapes.medium).combinedClickable(
        onLongClickLabel = if (onHold != null) "Which container?" else null,
        onLongClick = onHold,
        onClick = onTap,
    )
    CremaCard(modifier.then(tap)) {
        // proto v2 .brew-channel padding: 9px vertical / 13px horizontal (compact).
        val primColorNow = if (dimmed) MaterialTheme.colorScheme.onSurfaceVariant else primColor
        if (line != null) {
            // 3 dp gaps: a step's progress bar has to fit the row's 94 dp too.
            Column(Modifier.fillMaxWidth().padding(horizontal = 13.dp, vertical = 9.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                ChannelLabel(primLabel, primIcon, primColor, primExtra)
                Row(verticalAlignment = Alignment.Bottom) {
                    ChannelValue(primValue, primUnit, primColorNow, Modifier.weight(1f))
                    // Its unit names it: the chip has the label's row.
                    if (secLabel != null) ChannelValue(secValue, secUnit, secColor)
                }
                line()
            }
            return@CremaCard
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 13.dp, vertical = 9.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            // Primary (left).
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                ChannelLabel(primLabel, primIcon, primColor, primExtra)
                ChannelValue(primValue, primUnit, primColorNow)
                if (target != null) {
                    Text(target, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.72f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            // Secondary (right).
            if (secLabel != null) Column(Modifier.weight(1f), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(5.dp)) {
                Eyebrow(secLabel, color = secColor)
                ChannelValue(secValue, secUnit, secColor)
            }
        }
    }
}

@Composable
private fun ChannelLabel(label: String, icon: String, color: Color, extra: @Composable () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        PhIcon(icon, sizeDp = 14, tint = color)
        Eyebrow(label, color = color)
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) { extra() }
    }
}

@Composable
private fun ChannelValue(value: String, unit: String, color: Color, modifier: Modifier = Modifier) {
    Row(modifier, verticalAlignment = Alignment.Bottom) {
        Text(value, style = CremaTheme.readout.readoutSm.copy(fontSize = 24.sp, lineHeight = 26.sp), color = color, maxLines = 1, softWrap = false)
        Text(" $unit", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, softWrap = false)
    }
}

// ── Foot (split) ────────────────────────────────────────────────────────────

@Composable
private fun BrewFoot(
    // Narrow, stable params (review #43d / deferred #37): with the whole
    // MainUiState this foot re-executed on every telemetry tick; now it only
    // recomposes when a field it actually shows (machine state, steam temp,
    // tank level, mode clock…) changes — and its chips/buttons take
    // primitives, so they skip individually beneath it.
    machineState: String?,
    machineStateName: MachineState?,
    /** Wire substate name — drives the group-heater chip glyphs. */
    machineSubstate: String?,
    scaleName: String?,
    steamTemp: Float?,
    waterLevelMm: Float?,
    modeElapsedMs: Long,
    profileUploading: Boolean,
    targets: ModeTargets,
    /** The core's resolved hot-water target: the chip's amount or time. */
    hotWaterTarget: coffee.crema.core.HotWaterTarget?,
    /** False on a remote before the hub's first snapshot ("—" subs). */
    targetsKnown: Boolean,
    tempUnit: String,
    volumeUnit: String,
    waterLevelUnit: String,
    connected: Boolean,
    scaleConnected: Boolean,
    /** The Coffee button reads Stop: a shot runs or a start is pending. */
    coffeeShows: CoffeeButton,
    wakeLabel: String,
    /** The Steam button's line while a milk probe is in charge (#857). */
    steamProbeSub: String? = null,
    onPower: () -> Unit,
    /** Steam, Hot water and Flush: true when the chip showed its run's Stop at the touch (X60). */
    onSteam: (Boolean) -> Unit,
    onHotWater: (Boolean) -> Unit,
    onFlush: (Boolean) -> Unit,
    onCoffee: (CoffeeButton) -> Unit,
    pressGuard: PressGuard,
    /** The hot water now running: the chip's line. */
    water: WaterPourText? = null,
    /** Manual (brew-modes §3): its controls in place of Coffee, with Steam and Flush hidden. */
    manualControls: (@Composable () -> Unit)? = null,
    /** In place of Coffee alone: what the hub's run waits for, on a remote (#859). */
    coffeePlace: (@Composable () -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    Column(modifier) {
        Box(Modifier.fillMaxWidth().height(1.dp).background(MaterialTheme.colorScheme.outlineVariant))
        Row(
            modifier = Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            // Left meta cluster. On ~8" tablets (issue #35, second report:
            // 1340×800 ≈ 1000 dp wide) the full Machine · Scale · Steam · Tank
            // run overflowed under the right-side chips once everything
            // connected, clipping the Tank readout. Below 1100 dp the cluster
            // drops the two TEXT metas that are duplicated elsewhere —
            // machine state (timer/phase cards + the rail's DE1 dot) and the
            // scale (rail dot + Weight card) — and keeps the telemetry:
            // Power, the LIVE steam boiler temp (the Steam chip's sub-label
            // is the configured target, not a reading — this is its only
            // Brew-screen surface), and Tank.
            val compactFoot = coffee.crema.ui.windowContentDpSize().width.value < 1100
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                PowerButton(connected = connected, asleep = machineStateName == MachineState.Sleep, onClick = onPower)
                val steam = convertTemp(steamTemp, tempUnit)
                val tank = formatTankLevel(waterLevelMm, waterLevelUnit, volumeUnit)
                if (compactFoot) {
                    // Icons in place of the STEAM/TANK eyebrows — the phone
                    // stat tiles' vocabulary, ~half the width per meta.
                    FootMetaIcon("cloud", steam.value, steamTemp?.let { steam.unit })
                    FootMetaIcon("drop-half", tank.value, waterLevelMm?.let { tank.unit })
                } else {
                    FootMeta("Machine", machineState ?: "—")
                    FootDivider()
                    FootMeta("Scale", if (scaleConnected) (scaleName ?: "Scale") else "—")
                    FootDivider()
                    FootMeta("Steam", steam.value, steamTemp?.let { steam.unit })
                    FootMeta("Tank", tank.value, waterLevelMm?.let { tank.unit })
                }
            }
            // Right actions. Chip sub-labels are live (were hardcoded): resting
            // shows the *target* the firmware will hold (machine ShotSettings →
            // QC → legacy default), active shows an `elapsed / total s` counter
            // fed by the VM mode clock — web BrewDashboard chip-sub parity.
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val steaming = machineStateName == MachineState.Steam
                val dispensing = machineStateName == MachineState.HotWater
                val flushing = machineStateName == MachineState.HotWaterRinse
                val steamSub = steamProbeSub
                    ?: if (steaming) modeRunningSub(modeElapsedMs, targets.steamTimeoutS)
                    else if (!targetsKnown) UNKNOWN_VALUE
                    else "${formatTempCompact(targets.steamTempC, tempUnit)} · ${targets.steamTimeoutS.toInt()} s"
                val waterSub =
                    if (dispensing) water?.short ?: modeRunningSub(modeElapsedMs, targets.hotWaterTimeoutS)
                    else if (!targetsKnown) UNKNOWN_VALUE
                    else hotWaterTarget?.let { "${formatTempCompact(targets.hotWaterTempC, tempUnit)} · ${hotWaterRestingAmount(it, volumeUnit)}" }
                        ?: formatTempCompact(targets.hotWaterTempC, tempUnit)
                val flushSub =
                    if (flushing) modeRunningSub(modeElapsedMs, targets.flushTimeS)
                    else if (!targetsKnown) UNKNOWN_VALUE
                    else "${formatTempCompact(targets.flushTempC, tempUnit)} · ${targets.flushTimeS.toInt()} s"
                // Glyph lit once the heater each mode draws on is up to
                // temperature. Steam has its own boiler; Coffee, Hot water and
                // Flush all come off the group, so they share one signal.
                val steamHot = steamAtTemperature(steamTemp, targets.steamTempC)
                val groupHot = groupAtTemperature(machineSubstate)
                if (manualControls == null) {
                    ModeChip("Steam", steamSub, "cloud", CremaTheme.telemetry.modeSteam, active = steaming, enabled = connected, atTemperature = steamHot, tag = "brew-steam", guard = pressGuard, onTap = onSteam)
                }
                ModeChip("Hot water", waterSub, "drop", CremaTheme.telemetry.modeWater, active = dispensing, enabled = connected, atTemperature = groupHot, tag = "brew-water", guard = pressGuard, onTap = onHotWater)
                if (manualControls == null) {
                    ModeChip("Flush", flushSub, "sparkle", CremaTheme.telemetry.modeFlush, active = flushing, enabled = connected, atTemperature = groupHot, tag = "brew-flush", guard = pressGuard, onTap = onFlush)
                    if (coffeePlace != null) coffeePlace() else CoffeeCta(shows = coffeeShows, wakeLabel = wakeLabel, uploading = profileUploading, enabled = connected, onTap = onCoffee, guard = pressGuard)
                } else {
                    manualControls()
                }
            }
        }
    }
}

@Composable
private fun RowScope.FootMeta(label: String, value: String, unit: String? = null) {
    Row(
        Modifier.padding(end = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Eyebrow(label)
        if (unit != null) {
            CremaValueUnit(value, unit, valueSize = 13.sp)
        } else {
            Text(
                value,
                style = CremaTheme.readout.readoutSm.copy(fontSize = 13.sp, lineHeight = 18.sp, fontWeight = FontWeight.Normal),
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** Compact-foot meta: a Phosphor icon in place of the text eyebrow (the
 *  phone stat tiles' vocabulary — "cloud" = steam, "drop-half" = tank), so
 *  the ~8" foot carries the live telemetry at roughly half the width. */
@Composable
private fun RowScope.FootMetaIcon(icon: String, value: String, unit: String? = null) {
    Row(
        Modifier.padding(end = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        PhIcon(icon, sizeDp = 14, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        if (unit != null) {
            CremaValueUnit(value, unit, valueSize = 13.sp)
        } else {
            Text(
                value,
                style = CremaTheme.readout.readoutSm.copy(fontSize = 13.sp, lineHeight = 18.sp, fontWeight = FontWeight.Normal),
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun FootDivider() {
    Box(Modifier.width(1.dp).height(20.dp).background(MaterialTheme.colorScheme.outlineVariant))
}

@Composable
private fun PowerButton(connected: Boolean, asleep: Boolean, onClick: () -> Unit) {
    // Mirrors the web PowerButton: disconnected → red plug, asleep → moon,
    // awake → sun. The icon shows the current state; clicking toggles it.
    // The web --danger (dark theme) is #D26456 — a saturated terracotta, not
    // Material's washed-out pink error, which read too whitish when dimmed.
    val danger = Color(0xFFD26456)
    val tint = when {
        !connected -> danger
        asleep -> MaterialTheme.colorScheme.onSurfaceVariant
        else -> CremaTheme.telemetry.success
    }
    val icon = when {
        !connected -> "plugs"
        asleep -> "moon"
        else -> "sun"
    }
    // Disconnected mirrors the web button: faint-red fill + red border, and the
    // whole control dropped to 0.65 opacity so the red reads muted/greyed.
    Box(
        modifier = Modifier
            .size(40.dp)
            .then(if (!connected) Modifier.alpha(0.65f) else Modifier)
            .clip(CircleShape)
            .background(if (!connected) danger.copy(alpha = 0.12f) else MaterialTheme.colorScheme.surfaceContainerHigh)
            .then(if (!connected) Modifier.border(1.dp, danger.copy(alpha = 0.35f), CircleShape) else Modifier)
            .clickable(enabled = connected, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        PhIcon(icon, sizeDp = 18, tint = tint)
    }
}

@Composable
private fun ModeChip(
    label: String,
    sub: String,
    icon: String,
    modeColor: Color,
    active: Boolean,
    enabled: Boolean,
    /** Whether the heater this mode draws on is up to temperature. Dims the
     *  GLYPH ONLY — deliberately not the whole chip, because `enabled` already
     *  greys the chip to mean "you cannot press this". A cold heater is
     *  pressable: the DE1 queues the request and heats. Two greys with
     *  opposite meanings would be worse than none. */
    atTemperature: Boolean,
    tag: String,
    /** Its start takes no press meant for a sheet that just closed; its Stop always goes. */
    guard: PressGuard,
    /** True when the chip showed its run's Stop (`active`) at the touch (X60). */
    onTap: (Boolean) -> Unit,
) {
    val shown = rememberPressShown(active)
    val border = if (active) modeColor else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.10f)
    val bg = modeColor.copy(alpha = if (active) 0.20f else 0.14f)
    Row(
        modifier = Modifier
            .height(56.dp)
            // Disconnected: its own colour, dimmed, as the phone's pills and
            // web's chips (never a flat grey).
            .alpha(if (enabled) 1f else 0.55f)
            .clip(RoundedCornerShape(999.dp))
            .background(bg)
            .border(1.5.dp, border, RoundedCornerShape(999.dp))
            .testTag(tag)
            .pressOf(guard, tag, PressGuard.Control(active, starts = !active))
            .recordPressShown(shown)
            .clickable(enabled = enabled) { shown.take().let { if (it || guard.takesUncovered(tag)) onTap(it) } }
            .padding(horizontal = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        PhIcon(icon, sizeDp = 19, tint = if (atTemperature) modeColor else MaterialTheme.colorScheme.onSurfaceVariant)
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text(label, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurface)
            Text(sub, style = CremaTheme.readout.readoutSm.copy(fontSize = 10.5f.sp, lineHeight = 12.sp), color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (active) {
            Box(
                Modifier.size(18.dp).clip(CircleShape).background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.12f)),
                contentAlignment = Alignment.Center,
            ) { PhIcon("x", sizeDp = 10, tint = MaterialTheme.colorScheme.onSurfaceVariant) }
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
    // Tappable to start (Coffee) or stop (Stop); inert while a profile uploads
    // outside a start. Stop always stays tappable.
    val clickable = enabled && (shows != CoffeeButton.Coffee || !uploading)
    val label = when { running -> "Stop"; shows == CoffeeButton.Wake -> wakeLabel; uploading -> "Uploading…"; else -> "Coffee" }
    val icon = when { running -> "stop"; shows == CoffeeButton.Wake -> "sun"; uploading -> "arrows-clockwise"; else -> "coffee" }
    Row(
        modifier = Modifier
            .height(56.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(if (clickable || running) bg else bg.copy(alpha = 0.4f))
            .testTag("brew-coffee")
            .pressOf(guard, BIG_BUTTON, PressGuard.Control(shows, starts = shows == CoffeeButton.Coffee))
            .recordPressShown(shown)
            .clickable(enabled = clickable, onClick = tap)
            .padding(horizontal = 24.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        PhIcon(icon, sizeDp = 20, tint = fg)
        Text(
            label,
            style = MaterialTheme.typography.titleMedium.copy(fontSize = 16.sp, fontWeight = FontWeight.SemiBold),
            color = fg,
        )
    }
}

// ── Shared bits ─────────────────────────────────────────────────────────────

@Composable
private fun StatBar(fraction: Float, color: Color) {
    Box(
        Modifier
            .fillMaxWidth()
            .height(5.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(MaterialTheme.colorScheme.surfaceContainerHighest),
    ) {
        Box(
            Modifier
                .fillMaxWidth(fraction.coerceIn(0f, 1f))
                .fillMaxHeight()
                .clip(RoundedCornerShape(999.dp))
                .background(color),
        )
    }
}

private fun fmt(v: Float?, digits: Int = 1): String =
    if (v == null) "—" else fmt("%.${digits}f", v)


private fun phaseStepLabel(phase: String?): String = when (phase) {
    "Heating" -> "Heating"
    "Preinfusion" -> "Pre-infusion"
    "Pouring" -> "Extraction"
    "Ending" -> "Ending"
    else -> "Extraction"
}

private fun phaseTime(t: Float): String = when {
    t <= 0f -> "—"
    t < 1f -> fmt("%.1fs", t)
    else -> "${t.roundToInt()}s"
}

/** Readable text for a substate's variant name: substate 0x11 is the refill
 *  kit giving up on a refill (decaid ac3e433d), not a refill in progress. */
internal fun substateLabel(substate: String): String = when (substate) {
    "RefillStopped" -> "Refill stopped"
    else -> substate
}
