package coffee.crema.ui.screens

import coffee.crema.ui.HoldEditedShot
import coffee.crema.ui.STEP_LINES
import coffee.crema.ui.components.StepsCard
import coffee.crema.ui.shotDetailShown
import coffee.crema.core.ConfirmAction
import coffee.crema.ui.grinderRailDot
import coffee.crema.ui.probeRailDot
import kotlinx.coroutines.launch
import coffee.crema.ui.fmt
import android.text.format.DateUtils
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ui.convertPressure
import coffee.crema.ui.convertTemp
import coffee.crema.ui.flowMultiplierLine
import coffee.crema.ui.pourAverageLine
import coffee.crema.ui.convertWeight
import coffee.crema.ui.formatRatio
import coffee.crema.ui.formatWeight
import coffee.crema.ui.relativeAgo
import coffee.crema.history.ShotMeta
import coffee.crema.history.StoredShot
import androidx.compose.ui.platform.testTag
import coffee.crema.history.estimateModelLine
import coffee.crema.history.scaleStopLine
import coffee.crema.history.shownEstimateG
import coffee.crema.history.ShotRow as HistoryRow
import coffee.crema.history.joined
import coffee.crema.history.hasBrewSeries
import coffee.crema.ui.compare.CompareDialog
import coffee.crema.ui.compare.RowCheck
import coffee.crema.ui.compare.TabletCompareBar
import coffee.crema.ui.compare.rememberCompareSelection
import coffee.crema.ui.components.ShotPeopleFields
import coffee.crema.history.recentNames
import coffee.crema.beans.roastBand
import coffee.crema.core.daysOffRoast as coreDaysOffRoast
import coffee.crema.ui.freshnessColor
import coffee.crema.brew.methodIcon
import coffee.crema.brew.methodLabel
import coffee.crema.history.beanGrindLine
import coffee.crema.history.beanLabel
import coffee.crema.history.effectiveGrindSetting
import coffee.crema.history.formatShotDuration
import coffee.crema.history.grindLabel
import coffee.crema.history.isManualLog
import coffee.crema.history.methodOf
import coffee.crema.history.methodRatioLabel
import coffee.crema.ui.brewlog.BrewDateEditor
import coffee.crema.ui.brewlog.BrewSessionCanvas
import coffee.crema.ui.brewlog.BrewSparkChart
import coffee.crema.ui.brewlog.BrewLogOwner
import coffee.crema.ui.brewlog.LogBrewSheet
import coffee.crema.ui.brewlog.RowMethodMark
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.historyListKey
import coffee.crema.beans.controlKeys
import coffee.crema.ui.rememberListBool
import coffee.crema.ui.rememberListOptString
import coffee.crema.ui.rememberListString
import coffee.crema.ui.rememberListStrings
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import coffee.crema.ui.formatTemp
import coffee.crema.ui.components.CremaCard
import coffee.crema.ui.components.CremaEmptyState
import coffee.crema.ui.components.CremaFreshnessChip
import coffee.crema.ui.components.CremaHeaderBlock
import coffee.crema.ui.components.CremaStarRating
import coffee.crema.ui.components.HeaderBlockLine
import coffee.crema.ui.components.HeaderLineStyle
import coffee.crema.ui.components.CremaStepper
import coffee.crema.ui.components.CremaSparkChart
import coffee.crema.ui.components.CremaTextField
import coffee.crema.ui.components.CremaValueUnit
import coffee.crema.ui.theme.HankenGrotesk
import androidx.compose.material3.HorizontalDivider
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import coffee.crema.ui.components.CremaFilterChip
import coffee.crema.ui.components.CremaFilterDropdown
import coffee.crema.ui.components.CremaMultiFilterDropdown
import coffee.crema.ui.components.CremaSortControl
import coffee.crema.ui.components.SortKey
import coffee.crema.ui.components.CremaNavigationRail
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.CremaSearchPill
import coffee.crema.ui.components.PhIcon
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaIconButton
import coffee.crema.ui.components.CremaIconTone
import coffee.crema.ui.components.CremaSplitButton
import coffee.crema.ui.components.SplitMenuItem
import coffee.crema.ui.components.CremaOverflowMenu
import coffee.crema.ui.components.OverflowItem
import coffee.crema.ui.recipes.historyShotTime
import coffee.crema.ui.components.ShotQualityCard
import coffee.crema.core.ShotQualityReport
import coffee.crema.ui.theme.CremaTheme
import androidx.core.net.toUri
import coffee.crema.ui.UploadTarget
import coffee.crema.ui.uploadMenuEntry
import coffee.crema.ui.viewableTargets
import coffee.crema.ui.shareableTargets
import coffee.crema.ui.openUploadedCopy
import coffee.crema.ui.UploadPip
import coffee.crema.history.isBrewLog
import coffee.crema.ui.uploadPipFor
import androidx.compose.ui.graphics.Color
import coffee.crema.ui.shareUploadedLink
import coffee.crema.ui.recipes.runRowRoom

/*
 * History (shot log) — M4. A master-detail over the captured shots: the list on
 * the left, and a detail pane on the right with a metric strip + the shot's
 * static chart (ShotChart with live=false) over its stored telemetry slice.
 */
@OptIn(ExperimentalLayoutApi::class)
// Shot-log sort fields, labels and icons from the core (#641), the same six
// web draws; shared by the tablet sort control here and the phone history screen.
val historySortKeys: List<SortKey> by lazy { coffee.crema.history.historySortKeyList.controlKeys() }

@Composable
fun HistoryScreen(
    vm: MainViewModel,
    onNav: (String) -> Unit,
    onConnect: (String) -> Unit,
) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val matchMarks by vm.matchMarks.collectAsStateWithLifecycle()
    val flowCalUi by vm.flowCal.ui.collectAsStateWithLifecycle()
    val connected = ui.bleState == De1BleManager.State.READY
    val scaleConnected = ui.scaleState == ScaleBleManager.State.READY
    // Selection, search and every filter / sort live in the hoisted ListMemory
    // (issue #123): leaving for another tab or an editor, and a host swap, keep
    // them. The filters are shared with the phone's History.
    var selectedId by rememberListOptString("history/selected")
    var query by rememberListString("history/query", "")
    var range by rememberListString("history/range", "all")
    // Web history: per-profile filter pills ahead of the range chips.
    var profileFilter by rememberListOptString("history/profile")
    var pinnedOnly by rememberListBool("history/pinned", false)
    // All · Shots · Recipes (recipes-unified §4.6).
    var chipName by rememberListString("history/chip", coffee.crema.core.HistoryChip.ALL.name)
    val chip = coffee.crema.ui.historyChipOf(chipName)
    // Bean filter — scope the log to one bag (bean-workflow-unify §B).
    var beanFilter by rememberListOptString("history/bean")
    // Brew Log method filter (issue #10) — rendered only once a second
    // method exists in history, so espresso-only users never see it.
    var methodFilter by rememberListOptString("history/method")
    // Tag filters (#310 A2, owner question 2; several since #627): a shot
    // carries every one, its own tags, else its bag's.
    var tagFilters by rememberListStrings("history/tags", legacyKey = "history/tag")
    // A row to scroll to once (a deep link), through the list's index_of.
    var reveal by remember { mutableStateOf<String?>(null) }
    // The Log-brew sheet — the Brew Log's manual-entry door. Its draft is
    // VM-held ([MainViewModel.logBrew]) so a rotation across 840dp hands it to
    // the phone's pushed route intact; this tab shows it when it owns it.
    var sort by rememberListString("history/sort", "date")
    var sortDesc by rememberListBool("history/sortDesc", true) // newest / highest first
    // Compare: select 2–5 shots → overlay their curves in a modal (HistoryCompareHooks).
    val sel = rememberCompareSelection()
    // Shots missing from at least one enabled destination — the "Upload N" catch-up.
    val missingUploads = ui.sharing.missingUploadTotal
    var compareOpen by remember { mutableStateOf(false) }
    // The bean detail's "See all N shots" deep-links here: scope to that bag.
    LaunchedEffect(ui.pendingHistoryBeanId) {
        ui.pendingHistoryBeanId?.let {
            beanFilter = it
            range = "all"
            profileFilter = null
            vm.consumePendingHistoryBean()
        }
    }

    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) vm.importShots(uri)
    }
    var pendingExport by remember { mutableStateOf<String?>(null) }
    // octet-stream keeps the suggested `.crema.jsonl` name as given: with
    // "application/json" the storage provider appends ".json".
    val saveLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        val t = pendingExport; pendingExport = null
        if (uri != null && t != null) vm.writeTextToUri(uri, t)
    }
    val launchSave: (String, String?) -> Unit = { name, content -> if (content != null) { pendingExport = content; saveLauncher.launch(name) } }
    // "Replayable captures (.zip)" (#645): the zip's bytes wait for the picker.
    // The picker opens first; the zip is written straight into its file (#885).
    val zipLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        if (uri != null) vm.exportShotCaptures(uri)
    }
    // An export reads each shot whole first (#310 P4a), off the main thread.
    val exportScope = androidx.compose.runtime.rememberCoroutineScope()

    // Client-side search + time-range filter + sort over the shot log. The stat
    // strip is scoped to the same filtered set (issue 48) — it reflects what the
    // current filter / range shows, not all-time.
    // Bean filter: a coffee (every bag of it) or, from the bean detail's deep
    // link, one bag. The coffee resolves through the live library.
    // `now` is minute-bucketed so it doesn't bust the queries, and ticks by
    // itself so a range stays right on a screen nothing else recomposes.
    val nowBucket = coffee.crema.ui.rememberMinuteBucket()
    // The list, its stats and its facets: from the history index, a page at a
    // time, or from the in-memory rows while it can't answer (#310 A2).
    val filters = coffee.crema.history.HistoryFilters(query, range, profileFilter, beanFilter, methodFilter, tagFilters, pinnedOnly, sort, sortDesc, nowBucket, chip)
    val history = coffee.crema.ui.rememberHistoryList(vm, ui, filters, dayEdges = null)
    val shots = history.list
    // A shot held open though the list doesn't show it, until a filter
    // changes: a brew re-dated out of the filtered list, or a shot opened from
    // elsewhere (X6, #629).
    var heldShotId by remember { mutableStateOf<String?>(null) }
    // A shot with unsaved edits from the phone's detail (a resize or a
    // rotation across the breakpoint) opens here, held, with its edits: the
    // swap neither drops them nor asks (PR #1014 review 9).
    @Suppress("UNUSED_VARIABLE")
    val adoptedDraftShotId = remember {
        vm.shotEdits.draft?.shotId?.takeIf { id -> vm.shotEdits.unsaved(ui.history[id]) }?.also { id ->
            selectedId = id
            heldShotId = id
        }
    }
    // A filter change lets the held shot go; the first run is no change.
    val filterKey = listOf(query, range, profileFilter, beanFilter, methodFilter, tagFilters, pinnedOnly, chip)
    var heldForFilters by remember { mutableStateOf(filterKey) }
    LaunchedEffect(filterKey) {
        if (filterKey != heldForFilters) {
            heldForFilters = filterKey
            heldShotId = null
        }
    }
    // Brew's "Last shot" card (or a deep link) opens one shot here (X6, #629):
    // the filters stay as they are and the shot is held in the detail; the
    // list notes when the filters hide it. After the reset above, so it holds.
    LaunchedEffect(ui.pendingHistoryShotId) {
        ui.pendingHistoryShotId?.let {
            selectedId = it
            heldShotId = it
            reveal = it
            vm.consumePendingHistoryShot()
        }
    }
    // Default the detail to the top shot until the user picks one. The picked
    // shot shows from the rows in memory (an edit shows at once) while the
    // list lists it, or while it's held.
    val pickedRow = remember(ui.history.version, selectedId) { selectedId?.let { id -> ui.history[id] } }
    val pickedListed by androidx.compose.runtime.produceState<Boolean?>(null, shots, selectedId, shots.count) {
        value = selectedId?.let { shots.indexOf(it) != null }
    }
    val topId = shots.rowAt(0)?.id
    val topRow = remember(ui.history.version, topId) { topId?.let { id -> ui.history[id] } } ?: shots.rowAt(0)
    val listedSelection = pickedRow?.takeIf { pickedListed != false || it.id == heldShotId } ?: topRow
    // Every field edit waits in the shot's draft until Save (X43, amended
    // 2026-12-10). Picking another shot, a tab or Back with unsaved edits
    // asks "Discard unsaved changes?"; so does anything else that would show
    // another shot (a filter that drops it, a shot opened from elsewhere, a
    // new brew selecting itself, a delete): the edited shot stays held in the
    // detail while the question is up, and stays if the edits are kept.
    val edits = vm.shotEdits
    val draftRow = remember(ui.history.version, edits.draft?.shotId) { edits.draft?.shotId?.let { id -> ui.history[id] } }
    val unsaved = edits.unsaved(draftRow)
    val selected = shotDetailShown(listedSelection, draftRow, unsaved)
    val updatable = coffee.crema.ui.recipes.rememberUpdatableRecipe(vm, selected, ui)
    val runSection = coffee.crema.ui.recipes.rememberRunSection(vm, selected, ui)
    coffee.crema.ui.components.rememberConfirmLeave(dirty = unsaved, handleBack = unsaved, onLeave = { draftRow?.let { edits.discard(it.id) } })
    val leaveGuard = coffee.crema.ui.components.LocalLeaveGuard.current
    val pickShot: (String) -> Unit = { id ->
        if (id == selected?.id || leaveGuard == null) selectedId = id else leaveGuard.leaveThen { selectedId = id }
    }
    HoldEditedShot(listedSelection?.id, draftRow?.id, unsaved, leaveGuard, edits::discard) { hold ->
        // While asking (and after Keep editing) the edited shot is held; after
        // Discard, the selection the change asked for.
        val wantSel = selectedId
        val wantHeld = heldShotId
        selectedId = hold
        heldShotId = hold
        return@HoldEditedShot { selectedId = wantSel; heldShotId = wantHeld }
    }
    // A draft left from a shot no longer on screen (deleted, or a swap) is dropped.
    LaunchedEffect(edits.draft?.shotId, draftRow == null) {
        edits.draft?.takeIf { draftRow == null }?.let { edits.discard(it.shotId) }
    }
    // Whether the shot on screen has a replayable capture (#645), off the main thread.
    val selectedHasCapture by androidx.compose.runtime.produceState(false, selected?.id, ui.history.version) {
        value = selected?.id?.let { id -> kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) { vm.hasShotCapture(id) } } ?: false
    }

    Row(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
        CremaNavigationRail(
            active = "history",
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
        Column(Modifier.weight(1f).fillMaxHeight()) {
            // Short-window compaction (issue #35): on a landscape 8" tablet the
            // full eyebrow + headlineLarge + subtitle header ate ~100dp of a
            // ~700dp-tall window before the list. Below 800dp of height the
            // title drops to one compact line (the shot count lives in the
            // Shots stat tile anyway) and the stat tiles slim down.
            val shortWindow = coffee.crema.ui.windowContentDpSize().height.value < 800
            Row(
                Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, top = if (shortWindow) 12.dp else 20.dp, bottom = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                // Rows are "shots" only while the log is purely espresso —
                // once a pourover exists the page is honestly a brew log
                // (issue #10; web parity).
                // Once per change of the rows, not per recomposition: at 20,000 rows each pass costs (#310 P6a).
                val nonEsp = ui.history.anyNonEspresso
                val rowNoun = if (nonEsp) "brew" else "shot"
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    if (!shortWindow) Eyebrow("Library")
                    Text(
                        if (nonEsp) "Brew history" else "Shot history",
                        style = if (shortWindow) MaterialTheme.typography.headlineSmall else MaterialTheme.typography.headlineLarge,
                        color = MaterialTheme.colorScheme.onSurface,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (!shortWindow) Text(
                        "${ui.history.size} ${rowNoun}${if (ui.history.size == 1) "" else "s"} on this device",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                // The header row gained a fourth action (Log brew) — collapse
                // to icon buttons whenever the window is narrow OR short
                // (the compact-header variant already trades chrome for the
                // list), so the serif title never wraps a letter at a time.
                val narrowBar = coffee.crema.ui.windowContentDpSize().width.value < 1000 || shortWindow
                if (ui.history.isNotEmpty()) {
                    Spacer(Modifier.width(12.dp))
                    Column(if (narrowBar) Modifier.weight(1f) else Modifier.width(260.dp)) {
                        CremaSearchPill(
                            query = query,
                            onQueryChange = { query = it },
                            placeholder = "Search profile, bean, notes…",
                            modifier = Modifier.fillMaxWidth(),
                        )
                        // Search needs 3 characters (owner question 3); fewer filter nothing.
                        SearchTooShortHint(query)
                    }
                }
                if (narrowBar) {
                    // 7"/portrait: icon-only actions so the (long) title + search keep
                    // their width. Export's secondary "current filter" format stays a
                    // landscape affordance; the icon runs the primary all-shots export.
                    Spacer(Modifier.width(8.dp))
                    CremaIconButton("plus-circle", { vm.openLogBrew(BrewLogOwner.HISTORY) }, tone = CremaIconTone.Tonal)
                    Spacer(Modifier.width(4.dp))
                    CremaIconButton("upload-simple", { importLauncher.launch(arrayOf("application/json", "text/*", "*/*")) }, tone = CremaIconTone.Tonal)
                    if (missingUploads > 0) {
                        Spacer(Modifier.width(4.dp))
                        CremaIconButton("cloud-arrow-up", { vm.uploadMissing() }, tone = CremaIconTone.Tonal)
                    }
                    if (ui.history.isNotEmpty()) {
                        Spacer(Modifier.width(4.dp))
                        CremaIconButton("download-simple", { exportScope.launch { launchSave("crema-history.crema.jsonl", vm.shotsJson(null)) } }, tone = CremaIconTone.Tonal)
                        if (!sel.selecting && ui.history.size >= 2) {
                            Spacer(Modifier.width(4.dp))
                            CremaIconButton("arrows-left-right", sel::enter, tone = CremaIconTone.Tonal)
                        }
                    }
                } else {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(start = 8.dp)) {
                        // Log brew — the Brew Log's manual-entry door (issue #10):
                        // pourover / AeroPress / French press made off the machine.
                        CremaButton(
                            onClick = { vm.openLogBrew(BrewLogOwner.HISTORY) },
                            variant = CremaButtonVariant.Outlined,
                            icon = "plus-circle",
                            label = "Log brew",
                        )
                        CremaButton(
                            onClick = { importLauncher.launch(arrayOf("application/json", "text/*", "*/*")) },
                            variant = CremaButtonVariant.Outlined,
                            icon = "upload-simple",
                            label = "Import",
                        )
                        // Catch-up: every shot missing from an enabled destination, in one
                        // tap (web "Upload N"). Hidden at zero.
                        if (missingUploads > 0) {
                            CremaButton(
                                onClick = { vm.uploadMissing() },
                                variant = CremaButtonVariant.Outlined,
                                icon = "cloud-arrow-up",
                                enabled = !ui.sharing.catchUpBusy,
                                label = if (ui.sharing.catchUpBusy) "Uploading…" else "Upload $missingUploads",
                            )
                        }
                        if (ui.history.isNotEmpty()) {
                            CremaSplitButton(
                                icon = "download-simple",
                                label = "Export",
                                menuHead = "Export as",
                                onPrimary = { exportScope.launch { launchSave("crema-history.crema.jsonl", vm.shotsJson(null)) } },
                                items = listOf(
                                    SplitMenuItem("download-simple", "All shots (.crema.jsonl)", "Every shot, in Crema’s format. Web and Android import it.") { exportScope.launch { launchSave("crema-history.crema.jsonl", vm.shotsJson(null)) } },
                                    SplitMenuItem("funnel", "Current filter (.crema.jsonl)", "Only the ${shots.count ?: "…"} shot(s) the list shows now, in Crema’s format.") { exportScope.launch { launchSave("crema-history-filtered.crema.jsonl", vm.shotsJson(shots.ids())) } },
                                    SplitMenuItem("file-text", "Community v2 (.jsonl)", "Every shot, one JSON per line, portable across reaprime / Visualizer / de1app.") { exportScope.launch { launchSave("crema-history.jsonl", vm.shotsJson(null, community = true)) } },
                                    SplitMenuItem("file-code", "Replayable captures (.zip)", "Per-shot raw BLE bytes. Shots without a capture are skipped.") { exportScope.launch { if (vm.hasShotCaptures()) zipLauncher.launch("crema-captures.zip") } },
                                ),
                            )
                            if (!sel.selecting) {
                                CremaButton(
                                    onClick = sel::enter,
                                    variant = CremaButtonVariant.Outlined,
                                    icon = "arrows-left-right",
                                    label = "Compare",
                                    enabled = ui.history.size >= 2,
                                )
                            }
                        }
                    }
                }
            }
            if (!ui.historyLoaded) {
                // Not loaded is not empty (#310 P3a): no empty state until the rows land.
                coffee.crema.ui.components.HistoryLoadingSkeleton(Modifier.fillMaxSize())
            } else if (ui.history.isEmpty()) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    CremaEmptyState(
                        message = "No shots yet — pull one on Brew.",
                        // Web hi-empty-page: an import CTA so a fresh install can
                        // bring an existing history straight in.
                        action = {
                            CremaButton(
                                onClick = { importLauncher.launch(arrayOf("application/json", "text/*", "*/*")) },
                                variant = CremaButtonVariant.Outlined,
                                icon = "upload-simple",
                                label = "Import shots",
                            )
                        },
                    )
                }
            } else {
                coffee.crema.ui.HistoryChips(chip, { chipName = it.name }, Modifier.padding(bottom = 6.dp))
                StatsStrip(history.stats, ui.weightUnit, compact = shortWindow)
                // Profile pills (left) + bean / method / range / sort controls
                // (right). The Brew Log's method dropdown made the control
                // group wide enough to crush the pills into a one-word column
                // on a short/narrow tablet pane (phone landscape, 7"), so:
                // pills always scroll on ONE line, and under 1000dp the
                // controls drop to their own line (sized by the pane).
                val pills: @Composable (Modifier) -> Unit = { m ->
                    Row(m.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        // Per-profile pills (web .hi-filter p: pills) — only profiles
                        // that actually have shots, ordered by shot count.
                        // Facets (#310 A2): each over the filter minus its own dimension.
                        val byProfile = history.facets.profiles
                        CremaFilterChip(
                            label = "All",
                            selected = profileFilter == null,
                            count = coffee.crema.ui.rememberChipTotal(vm, chip, ui.history.size, ui.history.version),
                            onClick = { profileFilter = null },
                        )
                        // Pinned shots, once there are any (or while the filter is on).
                        val pinnedCount = history.facets.pinned
                        if (pinnedCount > 0 || pinnedOnly) {
                            CremaFilterChip(
                                label = "Pinned",
                                selected = pinnedOnly,
                                count = pinnedCount,
                                onClick = { pinnedOnly = !pinnedOnly },
                            )
                        }
                        // The six most used, the selected one, then "More…" (X10, #643).
                        val split = coffee.crema.history.profilePills(byProfile, profileFilter)
                        split.pills.forEach { (name, count) ->
                            CremaFilterChip(
                                label = name,
                                selected = profileFilter == name,
                                count = count,
                                onClick = { profileFilter = if (profileFilter == name) null else name },
                            )
                        }
                        if (split.more.isNotEmpty()) {
                            CremaFilterDropdown(
                                icon = "list-bullets",
                                keys = buildList {
                                    add(SortKey("", "More…"))
                                    split.more.forEach { (name, count) -> add(SortKey("p:$name", "$name · $count")) }
                                },
                                selectedKey = "",
                                onKeyChange = { k -> if (k.startsWith("p:")) profileFilter = k.removePrefix("p:") },
                                modifier = Modifier.testTag("history-profile-more"),
                            )
                        }
                    }
                }
                val controls: @Composable () -> Unit = {
                    // Bean — a split dropdown scoping the log to one coffee:
                    // every bag of it (roaster + name, [beanFilterOptions]).
                    // Only coffees with shots, most shots first; the bean
                    // detail's "See all N shots" deep link adds a leading
                    // "This bag" entry, and picking its coffee widens to all bags.
                    run {
                        val beanOptions = history.facets.beanOptions
                        if (beanOptions.isNotEmpty()) {
                            CremaFilterDropdown(
                                icon = "coffee-bean",
                                keys = buildList {
                                    add(SortKey("all", "All beans"))
                                    beanOptions.forEach { add(SortKey(it.key, it.label)) }
                                },
                                selectedKey = beanFilter ?: "all",
                                onKeyChange = { beanFilter = if (it == "all") null else it },
                            )
                        }
                    }
                    // Method — the Brew Log filter (issue #10). Only rendered
                    // once a second method exists, so espresso-only users
                    // never meet it.
                    run {
                        val byMethod = history.facets.methods
                        if (byMethod.size > 1 || methodFilter != null) {
                            CremaFilterDropdown(
                                icon = methodIcon(methodFilter),
                                keys = buildList {
                                    add(SortKey("all", "All methods"))
                                    byMethod.forEach { m -> add(SortKey(m, methodLabel(m))) }
                                    methodFilter?.takeIf { it !in byMethod }?.let { add(SortKey(it, methodLabel(it))) }
                                },
                                selectedKey = methodFilter ?: "all",
                                onKeyChange = { methodFilter = if (it == "all") null else it },
                            )
                        }
                    }
                    // Tags (#310 A2): the shot's own, else its bag's; once any shot has one.
                    run {
                        val tags = history.facets.tags
                        if (tags.isNotEmpty() || tagFilters.isNotEmpty()) {
                            CremaMultiFilterDropdown(
                                icon = "tag",
                                allLabel = "All tags",
                                options = tags.map { it.first },
                                selected = tagFilters,
                                onChange = { tagFilters = it },
                            )
                        }
                    }
                    // Date range — a split dropdown (calendar glyph · value),
                    // not pills: it's a low-frequency pick beside the sort.
                    CremaFilterDropdown(
                        icon = "calendar",
                        keys = listOf(
                            SortKey("all", "All time"),
                            SortKey("30d", "30 days"),
                            SortKey("7d", "7 days"),
                            SortKey("today", "Today"),
                        ),
                        selectedKey = range,
                        onKeyChange = { range = it },
                    )
                    CremaSortControl(
                        keys = historySortKeys,
                        selectedKey = sort,
                        descending = sortDesc,
                        onKeyChange = { key ->
                            sort = key
                            // A fresh field lands on its obvious direction (web
                            // DEFAULT_DIR): newest/highest first, names A→Z.
                            sortDesc = key !in setOf("profile", "bean")
                        },
                        onToggleDirection = { sortDesc = !sortDesc },
                    )
                }
                BoxWithConstraints(Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, top = 4.dp, bottom = 8.dp)) {
                    if (maxWidth >= 1000.dp) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            pills(Modifier.weight(1f))
                            controls()
                        }
                    } else {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            pills(Modifier.fillMaxWidth())
                            Row(
                                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(12.dp, Alignment.End),
                            ) { controls() }
                        }
                    }
                }
                // The shot opened from elsewhere is in the detail, but the
                // filters hide it from the list (X6, #629).
                if (heldShotId != null && selected?.id == heldShotId && pickedListed == false) {
                    HiddenByFiltersNote(
                        onClear = {
                            query = ""; range = "all"; profileFilter = null; beanFilter = null
                            methodFilter = null; tagFilters = emptyList(); pinnedOnly = false
                        },
                        modifier = Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, bottom = 8.dp),
                    )
                }
                if (sel.selecting) {
                    TabletCompareBar(
                        sel,
                        onCompare = { compareOpen = true },
                        modifier = Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, bottom = 8.dp),
                    )
                }
                Row(
                    Modifier.weight(1f).fillMaxWidth().padding(start = 24.dp, end = 24.dp, bottom = 12.dp),
                    horizontalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    // Scroll position per filter (issue #123), kept in ListMemory.
                    val lead = if (ui.saveMethodPrompt != null) 1 else 0
                    // A row's place comes from the list (index_of on the index, SPEC §7).
                    val count = shots.count ?: 0
                    val listState = coffee.crema.ui.rememberPagedListMemoryState(
                        historyListKey(range, profileFilter, beanFilter, methodFilter, sort, sortDesc, tagFilters),
                        count,
                    ) { k -> shots.indexOf(k)?.plus(lead) }
                    coffee.crema.ui.TrackVisibleRows(shots, listState) { (it - lead).coerceAtLeast(0) }
                    coffee.crema.ui.RevealRow(shots, listState, reveal, toItem = { it + lead }) { reveal = null }
                    val runRows = coffee.crema.ui.recipes.rememberRunRows(vm, shots, listState, ui) { (it - lead).coerceAtLeast(0) }
                    // Narrow 7" tablet: a slimmer shot list leaves the detail
                    // panel (7-metric row + chart) a usable width; 10" keeps 480.
                    val listWidth = if (coffee.crema.ui.windowContentDpSize().width.value < 1100) 320.dp else 480.dp
                    val stacked = rowsStacked(listWidth, androidx.compose.ui.platform.LocalDensity.current.fontScale)
                    LazyColumn(
                        state = listState,
                        modifier = Modifier.width(listWidth).fillMaxHeight(),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                        contentPadding = PaddingValues(top = 4.dp, bottom = 12.dp),
                    ) {
                        // "Save 'X' as a method?" after an "Other…" log (one time).
                        if (ui.saveMethodPrompt != null) {
                            item(key = "save-method-prompt") {
                                coffee.crema.ui.brewlog.SaveMethodPromptCard(vm, Modifier.padding(bottom = 6.dp))
                            }
                        }
                        items(count, key = { shots.keyAt(it) }) { i ->
                            val shot = shots.rowAt(i)
                            if (shot == null) {
                                // Not loaded yet: a placeholder, never "empty" (SPEC §7, rule 2).
                                coffee.crema.ui.HistoryRowSkeleton(64.dp)
                                return@items
                            }
                            ShotRow(
                                shot = shot,
                                recipe = runRows[shot.id],
                                linesKept = coffee.crema.ui.recipes.linesKept(shot),
                                selected = if (sel.selecting) sel.isPicked(shot.id) else shot.id == selected?.id,
                                syncing = shot.id in ui.sharing.uploadingShotIds,
                                pip = uploadPipFor(ui.sharing.uploadTargets[shot.id].orEmpty()),
                                weightUnit = ui.weightUnit,
                                toMatch = shot.id in matchMarks,
                                selecting = sel.selecting,
                                picked = sel.isPicked(shot.id),
                                dimmed = sel.atCap(shot.id),
                                onClick = { if (sel.selecting) sel.toggle(shot.id) else pickShot(shot.id) },
                                stacked = stacked,
                            )
                        }
                    }
                    if (selected != null) {
                        val detailContext = androidx.compose.ui.platform.LocalContext.current
                        // The shot whole (#310 P4a): its curve, recipe and brew series load
                        // with the selection; a result for a shot no longer selected is dropped.
                        val load = coffee.crema.ui.rememberLoadedShot(selected, vm::loadShot)
                        val full = (load as? coffee.crema.ui.ShotLoad.Ready)?.shot
                        // Core shot-quality analysis (Decenza port) — once per loaded
                        // shot, off the main thread; null (thin/malformed shot) renders nothing.
                        val quality = coffee.crema.ui.rememberOffMain(full) { full?.let(vm::analyzeShotQuality) }
                        // What ended each step, from the core, likewise; in the user's units.
                        val steps = coffee.crema.ui.rememberOffMain(Triple(full, ui.weightUnit, ui.pressureUnit)) { full?.let(vm::shotSteps) }
                        // The pour's averages (#299), from the core, likewise.
                        val pourAverages = coffee.crema.ui.rememberOffMain(full) { full?.let(vm::pourAverages) }
                        val gen = edits.generation
                        val draft = edits.draftFor(selected.id)
                        ShotDetail(
                            // As Save would leave it: the tiles and lines read the pending edits.
                            shot = edits.shown(selected),
                            full = full,
                            estimateSuffix = vm.flowCal.estimateSuffix(selected.estimateModelShots),
                            flowLine = { st, c ->
                                coffee.crema.ui.components.FlowCalShotLineFor(
                                    shotId = selected.id,
                                    profileId = selected.profileId,
                                    multiplier = selected.flowMultiplier,
                                    flow = flowCalUi,
                                    controller = vm.flowCal,
                                    nameOf = { id -> ui.profiles.firstOrNull { it.id == id }?.name ?: "a profile" },
                                    style = st,
                                    color = c,
                                )
                            },
                            loading = load is coffee.crema.ui.ShotLoad.Loading,
                            quality = quality,
                            stepLines = StepLines(steps.orEmpty(), STEP_LINES in ui.chartChannels) { vm.toggleChartChannel(STEP_LINES, it) },
                            pourAverages = pourAverages,
                            weightUnit = ui.weightUnit,
                            tempUnit = ui.tempUnit,
                            pressureUnit = ui.pressureUnit,
                            onRatingChange = { r -> vm.editShot(selected.id, gen) { it.copy(rating = r) } },
                            notesText = draft?.notes ?: selected.notes.orEmpty(),
                            onNotesChange = { t -> vm.editShot(selected.id, gen) { it.copy(notes = t) } },
                            nextPlanText = draft?.nextPlan ?: selected.nextPlan.orEmpty(),
                            onNextPlanChange = { t -> vm.editShot(selected.id, gen) { it.copy(nextPlan = t) } },
                            tagSuggestions = history.facets.tags.map { it.first },
                            onTagsChange = { t -> vm.editShotTags(selected, t, gen) },
                            onTagsTyping = { t -> vm.editShotTagsTyped(selected, t, gen) },
                            // Sorted once per history change, not per recomposition.
                            baristaNames = ui.history.baristaNames,
                            drinkerNames = ui.history.drinkerNames,
                            onPersonChange = { field, name ->
                                vm.editShot(selected.id, gen) {
                                    if (field == "barista") it.copy(barista = coffee.crema.history.Edit(name)) else it.copy(drinker = coffee.crema.history.Edit(name))
                                }
                            },
                            onStartFromShot = { vm.startFromShot(selected.id) },
                            onSaveAsRecipe = { vm.startSaveAsRecipe(coffee.crema.ui.recipes.RecipeDocOwner.HISTORY, selected.id) },
                            runSection = runSection,
                            runActions = coffee.crema.ui.recipes.RunSectionActions(
                                shotTime = ui::historyShotTime,
                                // Held, so it shows also when the filters hide it.
                                onOpenShot = { id ->
                                    val go = { selectedId = id; heldShotId = id; reveal = id }
                                    leaveGuard?.leaveThen(go) ?: go()
                                },
                                // Only picks; asked first, so a refusal costs no unsaved edits.
                                onMakeAgain = { id ->
                                    val go = { if (vm.makeAgain(id)) onNav("brew") }
                                    if (vm.mayMakeAgain(id)) leaveGuard?.leaveThen(go) ?: go()
                                },
                                updateRecipe = updatable,
                                onUpdateRecipe = { vm.startRecipeUpdate(selected.id) },
                                onEditRecipe = { vm.editRecipeDoc(coffee.crema.ui.recipes.RecipeDocOwner.HISTORY, it) },
                                onSaveAsRecipe = { vm.startSaveAsRecipe(coffee.crema.ui.recipes.RecipeDocOwner.HISTORY, selected.id) },
                                // Held: under the Recipes chip its row goes, and the shot stays open.
                                onTakeOut = { said -> selectedId = selected.id; heldShotId = selected.id; vm.runTakeOut.start(selected, said) },
                            ),
                            onLoadOnBrew = { vm.loadProfileOnBrew(selected.profileName) },
                            onExport = { exportScope.launch { vm.shotFile(selected.id)?.let { (name, text) -> launchSave(name, text) } } },
                            hasCapture = selectedHasCapture,
                            onDownloadCapture = { exportScope.launch { vm.shotCaptureFile(selected.id)?.let { (name, text) -> launchSave(name, text) } } },
                            onDelete = { remote -> vm.deleteShot(selected.id, alsoOnVisualizer = remote); selectedId = null },
                            onPinnedChange = { p -> vm.setShotPinned(selected.id, p) },
                            toMatchRow = { coffee.crema.ui.components.ShotToMatchRow(vm, selected, full) },
                            remoteDeleteAvailable = vm.canDeleteShotOnVisualizer(selected),
                            // One Upload row over Visualizer + Decent (a re-upload for a
                            // destination that already has the shot: Visualizer de-dupes
                            // by telemetry SHA; Decent replaces its copy) — #44 follow-up.
                            uploadTargets = ui.sharing.uploadTargets[selected.id].orEmpty(),
                            syncing = selected.id in ui.sharing.uploadingShotIds,
                            onUpload = { targets -> vm.uploadShotTo(selected, targets) },
                            // Delete drops the edits too: ask about them before the delete's own question.
                            askBeforeDelete = { go -> if (unsaved && leaveGuard != null) leaveGuard.leaveThen(go) else go() },
                            onViewUploaded = { t -> openUploadedCopy(detailContext, t) },
                            onShareUploaded = { t -> shareUploadedLink(detailContext, t) },
                            // Brew rows (issue #10): Log again re-opens the form
                            // seeded from this brew; manual rows keep their facts
                            // editable, re-settling the bag on a dose change.
                            onLogAgain = { vm.openLogBrew(BrewLogOwner.HISTORY, prefill = selected) },
                            onManualDoseChange = { v -> v?.let { vm.editShotDose(selected, it, gen) } },
                            onManualWaterChange = { v ->
                                v?.let { w -> vm.editShot(selected.id, gen) { if (selected.methodOf == "espresso") it.copy(yieldG = w) else it.copy(waterG = w) } }
                            },
                            onManualTempChange = { v -> v?.let { t -> vm.editShot(selected.id, gen) { it.copy(brewTempC = t) } } },
                            onManualTimeChange = { v -> v?.let { t -> vm.editShot(selected.id, gen) { it.copy(durationMs = t) } } },
                            onManualDateChange = { at ->
                                // A new date can move the brew out of the range:
                                // its detail stays open until a filter changes.
                                selectedId = selected.id
                                heldShotId = selected.id
                                vm.editShot(selected.id, gen) { it.copy(completedAtMs = at, dateRefused = false) }
                            },
                            onManualDateRefused = { bad -> vm.editShotDateRefused(selected, bad, gen) },
                            defaultPrivacy = ui.visualizer.privacy,
                            onPrivacyChange = { p -> vm.editShot(selected.id, gen) { it.copy(privacy = coffee.crema.history.Edit(p)) } },
                            // Post-hoc log fix-ups (issue #16): the dial-in loop spans
                            // shots, and the wrong bean is sometimes active at pull time.
                            beans = ui.beans,
                            roasters = ui.roasters,
                            onGrindChange = { g, scale -> vm.editShotGrind(edits.shown(selected), g, scale, gen) },
                            onGrindRpmChange = { rpm -> vm.editShotRpm(edits.shown(selected), rpm, gen) },
                            grinders = ui.grinders,
                            onGrinderChange = { name -> vm.editShotGrinder(selected, name, gen) },
                            onBeanChange = { bid -> vm.editShotBean(selected, bid, gen) },
                            edits = edits,
                            stored = selected,
                            onDoseChange = { d -> vm.editShotDose(selected, d, gen) },
                            onTdsChange = { t -> vm.editShot(selected.id, gen) { it.copy(tds = t) } },
                            onSaveEdits = { vm.saveShotEdits(selected.id) },
                            onDiscardEdits = { vm.discardShotEdits(selected.id) },
                            modifier = Modifier.weight(1f).fillMaxHeight(),
                        )
                    }
                }
            }
        }
    }

    if (compareOpen) {
        val compareRows = sel.picked.mapNotNull { id -> ui.history[id] }
        if (compareRows.size >= 2) {
            // Every selected shot loads whole first (SPEC §4: load all selected, then draw).
            val compareShots = coffee.crema.ui.rememberLoadedShots(compareRows, vm::loadShot)
            if (compareShots != null) CompareDialog(
                shots = compareShots,
                weightUnit = ui.weightUnit,
                tempUnit = ui.tempUnit,
                pressureUnit = ui.pressureUnit,
                onDismiss = { compareOpen = false },
            )
        } else {
            compareOpen = false
        }
    }

    LogBrewSheet(vm, owner = BrewLogOwner.HISTORY)
    // Save as recipe (R11): the Includes sheet, then the step editor over History.
    coffee.crema.ui.recipes.SaveAsRecipeSheet(vm)
    coffee.crema.ui.recipes.UpdateRecipeSheet(vm.recipeUpdates)
    coffee.crema.ui.recipes.RecipeDocEditorSheet(vm, owner = coffee.crema.ui.recipes.RecipeDocOwner.HISTORY)
}

// Aggregate stats strip — 6 tiles matching the prototype (.hist2-stats,
// repeat(6,1fr)): Today / This week / Total / Avg yield / Avg time / Avg rating.
// Counts interpolate ints directly ("$n", no %d/UByte crash); averages are
// Doubles, so %f is safe. Day/week boundaries are simple millis math off
// System.currentTimeMillis(); recomputed when `history` changes.
@Composable
private fun StatsStrip(stats: coffee.crema.core.BrewHistoryStats?, weightUnit: String, compact: Boolean = false) {
    // Stats over the passed (filter/range-scoped) list — issue 48, made
    // method-aware by the Brew Log (issue #10): count / beans-used / rating
    // span every row; the weight / ratio / time averages scope to espresso in
    // a mixed set (tagged "esp") or to the single method the set belongs to.
    // "Beans used" (Σ dose) replaces the beverage-weight tile — the inventory
    // number this feature exists for.
    // Worked out off the main thread (#310 A2: a query on the index, else over
    // the rows in memory), the last result on screen meanwhile; dashes until the first.
    val s = stats ?: coffee.crema.core.BrewHistoryStats(count = 0u, mixedMethods = false)
    val mixed = s.mixedMethods
    // A brew log once any row isn't espresso: the strip's scope says so (mixed, or one other method).
    val nonEsp = mixed || s.scopeMethod != null
    val noun = (if (nonEsp) "brew" else "shot") + if (s.count == 1u) "" else "s"
    // The espresso scope rides as its own tag (issue 02) — never glued into
    // the label, where a narrow tile hard-clipped it to "· ESF".
    val scope = if (mixed) "esp" else null
    // Six tiles (the Brew Log added "Beans used"). They wrap by the width the
    // strip actually gets: one row from 600dp, 3×2 below — never a thin,
    // clipped tile and never a sideways scroll.
    val beansUsed = convertWeight(s.beansUsedG?.toFloat(), weightUnit)
    val avgWt = convertWeight(s.avgWeightG?.toFloat(), weightUnit)
    val tiles: List<@Composable (Modifier) -> Unit> = listOf(
        { m -> StatTile(if (nonEsp) "Brews" else "Shots", if (stats == null) "—" else "${s.count}", noun, m, compact) },
        { m -> StatTile("Beans used", beansUsed.value, s.beansUsedG?.let { beansUsed.unit }, m, compact) },
        { m -> StatTile("Avg weight", avgWt.value, s.avgWeightG?.let { avgWt.unit }, m, compact, scope) },
        { m -> StatTile("Avg ratio", s.avgRatio?.let { fmt("1:%.1f", it) } ?: "—", null, m, compact, scope) },
        { m -> StatTile("Avg time", s.avgTimeS?.let { formatShotDuration((it * 1000).toLong()) } ?: "—", null, m, compact, scope) },
        { m -> StatTile("Avg rating", s.avgRating?.let { fmt("%.1f", it) } ?: "—", null, m, compact) },
    )
    BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 4.dp)) {
        val perRow = if (maxWidth >= 600.dp) 6 else 3
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            tiles.chunked(perRow).forEach { row ->
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    row.forEach { tile -> tile(Modifier.weight(1f)) }
                }
            }
        }
    }
}

@Composable
private fun StatTile(
    label: String,
    value: String,
    unit: String?,
    modifier: Modifier = Modifier,
    compact: Boolean = false,
    /** A scope tag ("esp" in a mixed set), kept whole while the label ellipsizes. */
    scope: String? = null,
) {
    CremaCard(modifier, shape = RoundedCornerShape(12.dp)) {
        Column(
            Modifier.padding(horizontal = if (scope != null) 12.dp else 16.dp, vertical = if (compact) 8.dp else 14.dp),
            verticalArrangement = Arrangement.spacedBy(if (compact) 2.dp else 4.dp),
        ) {
            if (scope == null) {
                Eyebrow(label)
            } else {
                // Label + scope on one line: the label ellipsizes cleanly
                // ("AVG WEI… · ESP") and the tag never clips (issue 02).
                val eyebrowStyle = MaterialTheme.typography.labelSmall.copy(fontSize = 10.5.sp)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        label.uppercase(),
                        style = eyebrowStyle,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                    Text(
                        " · ${scope.uppercase()}",
                        style = eyebrowStyle,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        softWrap = false,
                    )
                }
            }
            // PWA .hi-stat-val (22px mono) + em (11px SANS, half-size) — the unit must
            // be small + sans, not a 0.72x mono subscript (which read too big).
            // Compact (short-window) drops the value a step to trim the strip.
            CremaValueUnit(value, unit, valueSize = if (compact) 18.sp else 22.sp, unitSize = 11.sp, unitSans = true)
        }
    }
}

@Composable
internal fun ShotRow(
    shot: HistoryRow,
    /** What the row says about the recipe it came from; null = it came from none, or its run isn't read yet. */
    recipe: coffee.crema.core.RunRowView?,
    /** The lines it keeps room for under its name ([coffee.crema.ui.recipes.linesKept]). */
    linesKept: Int,
    selected: Boolean,
    syncing: Boolean,
    /** Cloud status across every enabled destination. */
    pip: UploadPip = UploadPip.Local,
    weightUnit: String,
    onClick: () -> Unit,
    /** The shot to match for its coffee and profile: a target, where a pinned shot says so. */
    toMatch: Boolean = false,
    selecting: Boolean = false,
    picked: Boolean = false,
    dimmed: Boolean = false,
    /** On two lines, the figures and stars under the name: a list too narrow for one (#1238). */
    stacked: Boolean = false,
) {
    // In the first column, stacked: the time over the curve or the mark.
    val lead = if (stacked) Modifier.width(72.dp) else Modifier
    Row(
        Modifier
            .fillMaxWidth()
            .then(if (dimmed) Modifier.alpha(0.4f) else Modifier)
            .clip(MaterialTheme.shapes.medium)
            .then(if (selected) Modifier.background(MaterialTheme.colorScheme.primary.copy(alpha = 0.12f)) else Modifier)
            .clickable(enabled = !dimmed, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        if (selecting) RowCheck(picked)
        val time: @Composable () -> Unit = {
            // Time column — wall-clock HH:mm over a compact relative (PWA .hi-row-time).
            val timeH = remember(shot.completedAtMs) {
                java.text.SimpleDateFormat("HH:mm", java.util.Locale.getDefault()).format(java.util.Date(shot.completedAtMs))
            }
            Column(if (stacked) lead else Modifier.width(58.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                CremaValueUnit(timeH, null, valueSize = 12.sp)
                Text(
                    relativeAgo(shot.completedAtMs),
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp),
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.45f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        val mark: @Composable () -> Unit = {
            // The sparkline slot: the row's stored spark (#310 P4a), drawn from the
            // DE1 telemetry or a guided brew's weight curve; else the bare method
            // mark (issue #10). A recipe's row wears its recipe's mark instead, as
            // drawn, which also leaves its lines the room.
            val spark = remember(shot.summary.spark) { coffee.crema.history.decodeSpark(shot.summary.spark) }
            if (spark != null && recipe == null) {
                coffee.crema.ui.components.ShotSparkChart(
                    spark = spark,
                    modifier = Modifier
                        .width(72.dp)
                        .height(32.dp)
                        .clip(RoundedCornerShape(6.dp))
                        .background(MaterialTheme.colorScheme.surfaceContainerLowest),
                )
            } else if (recipe != null) {
                coffee.crema.ui.brewlog.RowRecipeIcon(recipe, badgeDp = 34)
            } else {
                RowMethodMark(shot.methodOf)
            }
        }
        val main: @Composable (Modifier) -> Unit = { place ->
            // Main — profile name over the bean (PWA .hi-row-main). Brew rows show
            // the recipe / method name with a quiet "logged" provenance tag.
            val line = if (recipe != null) coffee.crema.ui.recipes.runRowLine(recipe, shot) else shot.beanGrindLine
            Column(
                place.runRowRoom(linesKept, recipe?.parts, line, 2.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                val marks = (if (shot.isManualLog) " · logged" else "") +
                    // A replay of a capture is marked (#488 batch 6): it never uploads.
                    (if (shot.replay) " · $REPLAY_MARK" else "") + if (shot.pinned && !toMatch) " · pinned" else ""
                val nameStyle = MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp, fontWeight = FontWeight.Medium)
                // A long name gives way to the target.
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (recipe != null) {
                        coffee.crema.ui.recipes.RunRowTitle(recipe, marks, nameStyle, Modifier.weight(1f, fill = false))
                    } else {
                        Text(
                            coffee.crema.history.shotTitle(shot) + marks,
                            style = nameStyle,
                            color = MaterialTheme.colorScheme.onSurface,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false).testTag("row-name"),
                        )
                    }
                    if (toMatch) coffee.crema.ui.components.ShotToMatchMark()
                }
                // Bean + the grind it was pulled at (issue #16) — the reporter
                // scans the list for "what did I grind last time". No line without either.
                val lineStyle = MaterialTheme.typography.bodySmall.copy(fontSize = 11.sp)
                val lineColor = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.5f)
                if (linesKept > 0) {
                    coffee.crema.ui.recipes.RunRowLines(recipe?.parts, line, lineStyle, lineColor)
                } else if (line != null) {
                    Text(line, style = lineStyle, color = lineColor, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                // One glance-able journal line: the forward-looking plan when
                // set (the most actionable thing a row can say), else the
                // tasting notes. Absent \u2192 no extra line, layout unchanged.
                val snippet = shot.nextPlan?.trim()?.takeIf { it.isNotEmpty() }
                    ?: shot.notes?.trim()?.takeIf { it.isNotEmpty() }
                if (snippet != null) {
                    Text(
                        snippet.replace(Regex("\\s+"), " "),
                        style = MaterialTheme.typography.bodySmall.copy(
                            fontSize = 11.sp,
                            fontStyle = androidx.compose.ui.text.font.FontStyle.Italic,
                        ),
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.65f),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
        val figures: @Composable () -> Unit = {
            // Ratio + Yield metrics, each value over a dimmed caps label (PWA
            // .hi-row-metric). Filter brews speak water-in (issue #10).
            // A recipe's row leaves the ratio out, as drawn: its name and steps need the room.
            if (recipe == null) RowMetric(shotRatio(shot) ?: "—", null, "Ratio")
            val isFilterBrew = shot.methodOf != null && shot.methodOf != "espresso" && (shot.waterG ?: 0f) > 0f
            val runTime = recipe?.time
            if (runTime != null) {
                RowMetric(runTime, null, "Time")
            } else if (isFilterBrew) {
                val rowWater = convertWeight(shot.waterG, weightUnit)
                RowMetric(rowWater.value, rowWater.unit, "Water")
            } else {
                val est = shot.shownEstimateG?.let { convertWeight(it, weightUnit) }
                if (est != null) {
                    RowMetric(est.value, est.unit, "Yield est.")
                } else {
                    val rowYield = convertWeight(shot.yieldG, weightUnit)
                    RowMetric(rowYield.value, shot.yieldG?.let { rowYield.unit }, "Yield")
                }
            }
        }
        // Inline rating: compact stars, faint when unrated.
        val stars: @Composable () -> Unit = {
            CremaStarRating(
                shot.rating ?: 0,
                modifier = Modifier.testTag("row-stars"),
                starDp = 11,
                emptyTint = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.35f),
            )
        }
        val cloud: @Composable () -> Unit = {
            // Visualizer sync pip (web .hi-row pip): cloud-check once uploaded,
            // a spinner mid-upload, a faint cloud when local-only.
            when {
                // Brew-log rows never upload (issue #10), nor does a replay (#488
                // batch 6), so they carry no cloud pip.
                shot.isBrewLog || shot.replay -> {}
                syncing -> CircularProgressIndicator(
                    modifier = Modifier.size(12.dp),
                    strokeWidth = 1.5.dp,
                    color = MaterialTheme.colorScheme.primary,
                )
                pip == UploadPip.Uploaded -> PhIcon("cloud-check", sizeDp = 13, tint = CremaTheme.telemetry.success)
                // On some enabled destinations, missing from another.
                pip == UploadPip.Partial -> PhIcon("cloud-arrow-up", sizeDp = 13, tint = Color(0xFFDBA764))
                else -> PhIcon("cloud", sizeDp = 13, tint = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.25f))
            }
        }
        if (!stacked) {
            time(); mark(); main(Modifier.weight(1f)); figures(); stars(); cloud()
        } else {
            // Web's stacked row (#423): the time and name, then the curve, the
            // stars and the figures under them; the pip beside both.
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    time(); main(Modifier.weight(1f))
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Box(lead) { mark() }
                    Box(Modifier.weight(1f)) { stars() }
                    figures()
                }
            }
            cloud()
        }
    }
}


/**
 * Whether the rows of a list [width] wide go on two lines (#1238), as web's
 * do (`STACK_BELOW`, #423): one line needs about 440 dp of text besides the
 * name at the default size, so a larger text size stacks them sooner. The
 * 480 dp list on a 1280 dp tablet stays on one line; the 320 dp one at
 * 1024 dp stacks.
 */
internal fun rowsStacked(width: Dp, fontScale: Float): Boolean = (width - 24.dp) / fontScale < 440.dp

// One right-aligned list-row metric: a mono value (+ small unit) over a dimmed
// uppercase label (PWA .hi-row-metric / .hi-row-metric-l).
@Composable
private fun RowMetric(value: String, unit: String?, label: String) {
    Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(1.dp)) {
        CremaValueUnit(value, unit, valueSize = 13.sp, unitSize = 10.sp)
        Text(
            label.uppercase(),
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp, letterSpacing = 0.3.sp),
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.4f),
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ShotDetail(
    shot: HistoryRow,
    /** The shot whole (#310 P4a): its curve, recipe and brew series. Null while it loads, or if it can't be read. */
    full: StoredShot?,
    /** The shot is still loading: the charts show a skeleton, not "no telemetry". */
    loading: Boolean,
    /** The core's shot-quality report, or null when unanalyzable (no block). */
    quality: ShotQualityReport?,
    /** What ended each step, and the graph's step lines. */
    stepLines: StepLines,
    /** The pour's averages (#299), or null with no pour (no line). */
    pourAverages: coffee.crema.core.PourAverages?,
    weightUnit: String,
    tempUnit: String,
    pressureUnit: String,
    modifier: Modifier,
    /** The star rating (0 clears); it waits for Save. */
    onRatingChange: (Int) -> Unit,
    /** The notes as typed (the draft's, else the saved), and their edit. */
    notesText: String = shot.notes.orEmpty(),
    onNotesChange: (String) -> Unit = {},
    nextPlanText: String = shot.nextPlan.orEmpty(),
    onLoadOnBrew: () -> Unit,
    onExport: () -> Unit,
    onDelete: (alsoOnVisualizer: Boolean) -> Unit,
    /** The shot has a replayable capture (#645); otherwise the item is greyed out. */
    hasCapture: Boolean = false,
    onDownloadCapture: () -> Unit = {},
    /** Pin or unpin (#311); null hides the action. */
    onPinnedChange: ((Boolean) -> Unit)? = null,
    /** "Use this" as the shot to match, under the rating. */
    toMatchRow: @Composable () -> Unit = {},
    /** Whether the delete confirm offers "Also delete on Visualizer". */
    remoteDeleteAvailable: Boolean = false,
    /**
     * The cloud destinations (Visualizer, Decent) with their enabled /
     * uploaded state for this shot — folded into ONE "Upload" menu row by
     * [uploadMenuEntry] plus a "View on X" per destination that holds the
     * shot, so adding a destination never adds a row.
     */
    uploadTargets: List<UploadTarget> = emptyList(),
    /** An upload of this shot is in flight — the Upload row hides until it lands. */
    syncing: Boolean = false,
    /** Push this shot to the given destinations (a re-upload for ones that already have it). */
    onUpload: (List<UploadTarget>) -> Unit = {},
    /** Open an uploaded copy ("View on X"). */
    onViewUploaded: (UploadTarget) -> Unit = {},
    /** Share the public link to an uploaded copy (system share sheet). */
    onShareUploaded: (UploadTarget) -> Unit = {},
    /** The Sharing default the "Default" privacy chip names. */
    defaultPrivacy: String = "unlisted",
    /** Per-shot privacy override edit; null reverts to the Sharing default. */
    onPrivacyChange: (String?) -> Unit = {},
    /** The core's " · learned from 12 weighed shots" for the estimate (#675). */
    estimateSuffix: String = "",
    /** The flow line (#673/#674): the multiplier and calibration's note. */
    flowLine: @Composable (androidx.compose.ui.text.TextStyle, androidx.compose.ui.graphics.Color) -> Unit = { st, c ->
        flowMultiplierLine(shot.flowMultiplier)?.let { Text(it, style = st, color = c) }
    },
    /** The library, for Change bean. */
    beans: List<coffee.crema.core.Bean> = emptyList(),
    roasters: List<coffee.crema.core.Roaster> = emptyList(),
    /** Edit the grind recorded on this shot (issue #16): a number on the shot's grinder's scale. */
    onGrindChange: (Double, coffee.crema.core.GrindScale) -> Unit = { _, _ -> },
    /** Edit the shot's grinding speed, rpm (null clears; grinder-ble §4.2). */
    onGrindRpmChange: (Int?) -> Unit = {},
    /** The grinders, for the shot's grind scale (#488). */
    grinders: List<coffee.crema.core.Grinder> = emptyList(),
    /** Change or clear the grinder this shot names (N7); null clears. */
    onGrinderChange: (String?) -> Unit = {},
    /** Re-attribute this shot to another bean; null = no bean (issue #16). */
    onBeanChange: (String?) -> Unit = {},
    /** Edit the forward-looking "next time" plan (local-only). */
    onNextPlanChange: (String) -> Unit = {},
    /** Tags used on other shots, the tags field's suggestions (#626). */
    tagSuggestions: List<String> = emptyList(),
    /** A tag edit (#626); null hides the field. */
    onTagsChange: ((List<String>) -> Unit)? = null,
    /** The tag being typed, before Done (held in the draft, review 8). */
    onTagsTyping: ((String) -> Unit)? = null,
    /** Barista / drinker names used before, most recent first. */
    baristaNames: List<String> = emptyList(),
    drinkerNames: List<String> = emptyList(),
    /** Edit who made (`"barista"`) or drank (`"drinker"`) it; null clears. */
    onPersonChange: (field: String, name: String?) -> Unit = { _, _ -> },
    /** Prefill Brew from this shot: profile + grind + yield target. */
    onStartFromShot: (() -> Unit)? = null,
    /** Save as recipe (recipes-unified §6.1): the Includes sheet. */
    onSaveAsRecipe: (() -> Unit)? = null,
    /** The row's Recipe section (recipes-unified §4.6), and what its buttons do; null = not in a run. */
    runSection: coffee.crema.ui.recipes.RunSection? = null,
    runActions: coffee.crema.ui.recipes.RunSectionActions? = null,
    /** Brew rows (issue #10): re-open the Log-brew form seeded from this
     *  brew, dated now — the Brew Log's "Start from this shot" sibling. */
    onLogAgain: (() -> Unit)? = null,
    /** Manual brew rows: edit the user-entered facts (re-settles the bag
     *  on a dose change at the call site). Null = read-only. */
    onManualDoseChange: ((Float?) -> Unit)? = null,
    onManualWaterChange: ((Float?) -> Unit)? = null,
    onManualTempChange: ((Float?) -> Unit)? = null,
    /** Brew time, ms (web parity — the storyboard had deferred it on Android). */
    onManualTimeChange: ((Long?) -> Unit)? = null,
    /** When it was brewed; the row moves to its place by date. */
    onManualDateChange: ((Long) -> Unit)? = null,
    /** The date field holds a refused date (true) or a good one again (review 11). */
    onManualDateRefused: ((Boolean) -> Unit)? = null,
    /** The shot's pending edits (X43): null hides Save, Discard changes and the dose stepper. */
    edits: coffee.crema.ui.ShotEditSession? = null,
    /** The shot as stored ([shot] is as Save would leave it). */
    stored: HistoryRow? = null,
    /** A dose step (held until Save). */
    onDoseChange: ((Float) -> Unit)? = null,
    /** The TDS field as typed (#767). */
    onTdsChange: ((String) -> Unit)? = null,
    /** Save every pending edit: one write, one bag re-settle, one sync. */
    onSaveEdits: (() -> Unit)? = null,
    /** Drop every pending edit (⋮ Discard changes). */
    onDiscardEdits: (() -> Unit)? = null,
    /** Run a delete's question after any unsaved edits are discarded. */
    askBeforeDelete: (go: () -> Unit) -> Unit = { it() },
) {
    // Whether there's anything to discard, and whether Save can run (a net
    // change, no refused date, no Save running).
    val unsaved = edits != null && edits.unsaved(stored)
    val saveable = edits != null && edits.saveable(stored)
    // Brew Log rows (issue #10).
    val method = shot.methodOf
    val isBrew = method != null
    val manual = shot.isManualLog
    // The pane scrolls: the chart keeps its full (pre-quality-card) height and
    // the quality card / rating / notes live below the fold instead of
    // squeezing the chart (user feedback 2026-07-07).
    // The pane's visible height (measured before the scroll), so the brew
    // chart never outgrows it: a phone in landscape leaves this pane ~200dp.
    var paneHeightPx by remember { mutableStateOf(0) }
    var confirmDelete by remember(shot.id) { mutableStateOf(false) }
    var changeBean by remember(shot.id) { mutableStateOf(false) }
    // The head (profile, bean, Save, ⋮) stays pinned; the rest scrolls under it.
    Column(modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        // Detail head — the Brew header's PROFILE + BEAN blocks over the shot's
        // frozen snapshot (issue #16 round 4: the SAME shared components, not a
        // lookalike). The one deliberate difference from Brew: the pull
        // timestamp rides the profile block's eyebrow row — a shot is an
        // archival record.
        //
        // Sized by the detail PANE, not the screen (issue 01): below ≈520dp
        // (a tablet-rail pane in portrait) the Bean block stacks under the
        // Method/Profile block and the timestamp drops to its own line under
        // the eyebrow, so the title keeps its width. Wide panes keep the
        // side-by-side head. Brew and machine rows share this head.
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val narrow = maxWidth < 520.dp
            val stampText = remember(shot.completedAtMs) {
                java.text.SimpleDateFormat("MMM d · HH:mm", java.util.Locale.getDefault())
                    .format(java.util.Date(shot.completedAtMs))
            }
            val stamp: @Composable () -> Unit = {
                Text(
                    stampText,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    softWrap = false,
                )
            }
            val profileBlock: @Composable (Modifier) -> Unit = { m ->
                CremaHeaderBlock(
                    eyebrow = if (isBrew) "Method" else "Profile",
                    eyebrowTrailing = if (narrow) null else stamp,
                    eyebrowBelow = if (narrow) stamp else null,
                    title = when {
                        isBrew -> (shot.recipeName ?: methodLabel(method)) + if (manual) " · logged" else ""
                        else -> (shot.profileName?.trim()?.takeIf { it.isNotEmpty() } ?: coffee.crema.history.UNTITLED_SHOT) +
                            if (shot.replay) " · $REPLAY_MARK" else ""
                    },
                    // A shot's profile is a historical fact — no picker, no caret.
                    showCaret = false,
                    modifier = m,
                    lines = if (isBrew) buildList {
                        // Brew rows: time · water (or yield) · ratio.
                        val meta = listOfNotNull(
                            shot.durationMs.takeIf { it > 0 }?.let { formatShotDuration(it) },
                            shot.waterG?.takeIf { it > 0f }?.let { "${it.toInt()} g water" }
                                ?: shot.yieldG?.let { formatWeight(it, weightUnit) },
                            shot.methodRatioLabel(),
                        ).joinToString(" · ")
                        if (meta.isNotBlank()) add(HeaderBlockLine(meta))
                    } else buildList {
                        // Brew's two profile lines, read from the shot's embedded
                        // profile snapshot — the JSON-v2 shape capture freezes
                        // (title/steps/target_weight, snake_case) — targets +
                        // character; the shot's ACTUALS live in the tiles below.
                        val wire = full?.profile
                        fun field(key: String) = (wire?.get(key) as? JsonPrimitive)?.contentOrNull
                        val dose = field("dose")?.toFloatOrNull() ?: shot.doseG
                        val yieldOut = field("target_weight")?.toFloatOrNull() ?: shot.yieldTargetG
                        // Brew temp = the first step's setpoint (v2 has no
                        // top-level brew temp).
                        val temp = ((wire?.get("steps") as? JsonArray)?.firstOrNull() as? JsonObject)
                            ?.let { (it["temperature_c"] as? JsonPrimitive)?.contentOrNull?.toFloatOrNull() }
                        val meta = listOfNotNull(
                            if (dose != null && yieldOut != null) formatRatio(dose, yieldOut) else null,
                            yieldOut?.let { formatWeight(it, weightUnit) },
                            temp?.let { formatTemp(it, tempUnit) },
                        ).joinToString(" · ")
                        if (meta.isNotBlank()) add(HeaderBlockLine(meta))
                        // .bh-spec — "{beverage} · {author}" (v2 carries no roast).
                        val spec = listOfNotNull(
                            field("beverage_type")?.replaceFirstChar { it.uppercase() },
                            field("author")?.takeIf { it.isNotBlank() },
                        ).joinToString(" · ")
                        if (spec.isNotBlank()) add(HeaderBlockLine(spec, HeaderLineStyle.Spec))
                    },
                )
            }
            val beanBlock: @Composable (Modifier) -> Unit = { m ->
                // Bean block — tap to re-attribute. The freshness chip is STATIC:
                // the bean's age at PULL time ("7d off roast" forever if it was
                // pulled at 7 days), not today's age. The grind moved here from the
                // profile meta (user direction) — the shot's recorded grind, else
                // the snapshot reference, exactly what History rows show.
                run {
                    val daysAtPull = remember(shot.id) {
                        coreDaysOffRoast(shot.bean?.roastedOn, null, null, shot.completedAtMs)?.toInt()
                    }
                    CremaHeaderBlock(
                        eyebrow = "Bean",
                        eyebrowTrailing = if (daysAtPull != null) {
                            {
                                CremaFreshnessChip(
                                    "${daysAtPull}d off roast",
                                    freshnessColor(false, shot.bean?.roastLevel?.toInt(), daysAtPull),
                                )
                            }
                        } else {
                            null
                        },
                        title = shot.beanLabel ?: "No bean",
                        caretAtEnd = true,
                        onClick = { changeBean = true },
                        modifier = m,
                        lines = buildList {
                            val spec = listOfNotNull(
                                roastBand(shot.bean?.roastLevel?.toInt()),
                                shot.grindLabel,
                                shot.bean?.grinder?.takeIf { it.isNotBlank() },
                            ).joinToString(" · ")
                            if (spec.isNotBlank()) add(HeaderBlockLine(spec, HeaderLineStyle.Spec))
                            val tags = shot.bean?.tags?.filter { it.isNotBlank() }.orEmpty().joinToString(" · ")
                            if (tags.isNotBlank()) add(HeaderBlockLine(tags, HeaderLineStyle.Tags))
                        },
                    )
                }
            }
            // Discard changes drops every pending edit; greyed out with none.
            val discardItem = onDiscardEdits?.let { OverflowItem("x", coffee.crema.ui.components.DISCARD_CHANGES_LABEL, it, enabled = unsaved) }
            // Save, always in the head beside ⋮: greyed out until something differs.
            val save: @Composable () -> Unit = {
                onSaveEdits?.let { onSave ->
                    CremaButton(
                        onClick = onSave,
                        label = "Save",
                        enabled = saveable,
                        modifier = Modifier.testTag(coffee.crema.ui.components.SHOT_SAVE_TAG),
                    )
                }
            }
            val menu: @Composable () -> Unit = {
                CremaOverflowMenu(items = buildList {
                    if (isBrew) {
                        // Brew rows (issue #10): the machine actions don't apply;
                        // "Log again" is the dial-in loop's sibling, and logged
                        // brews never touch Visualizer.
                        onLogAgain?.let { add(OverflowItem("arrow-counter-clockwise", "Log again", it)) }
                        // The Recipe section has its own.
                        onSaveAsRecipe?.takeIf { runSection == null }?.let { add(OverflowItem("book-open", "Save as recipe…", it)) }
                        add(OverflowItem("download-simple", "Download shot", onExport))
                        onPinnedChange?.let { add(OverflowItem(if (shot.pinned) "push-pin-fill" else "push-pin", if (shot.pinned) "Unpin" else "Pin", { it(!shot.pinned) })) }
                        discardItem?.let(::add)
                        add(OverflowItem("trash", "Delete brew", { askBeforeDelete { confirmDelete = true } }, danger = true))
                        return@buildList
                    }
                    // The full dial-in leads; the profile-only reload stays for
                    // users who want just the recipe (web SplitButton parity).
                    onStartFromShot?.let { add(OverflowItem("coffee", "Start from this shot", it)) }
                    onSaveAsRecipe?.takeIf { runSection == null }?.let { add(OverflowItem("book-open", "Save as recipe…", it)) }
                    add(OverflowItem("arrow-counter-clockwise", "Load profile only", onLoadOnBrew))
                    add(OverflowItem("download-simple", "Download shot", onExport))
                    // #645: the shot's raw BLE bytes, as web offers; greyed out without one.
                    add(OverflowItem("file-code", "Download replayable capture", onDownloadCapture, enabled = hasCapture))
                    // One "Upload" row for every cloud destination (Visualizer, Decent),
                    // naming the ones still missing the shot; a "View on X" per
                    // destination that holds it. Nothing connected → the row stays
                    // VISIBLE but disabled — a hidden action is undiscoverable.
                    // Hidden while an upload of this shot is in flight (no double POST).
                    if (!syncing) {
                        val entry = uploadMenuEntry(uploadTargets)
                        add(OverflowItem("cloud-arrow-up", entry.title, { onUpload(entry.targets) }, enabled = entry.enabled))
                    }
                    viewableTargets(uploadTargets).forEach { t ->
                        add(OverflowItem("arrow-square-out", "View on ${t.name}", { onViewUploaded(t) }))
                    }
                    // Share = the PUBLIC link to an uploaded copy: one row when the shot
                    // is shareable from one destination, one per destination otherwise.
                    val shareable = shareableTargets(uploadTargets)
                    shareable.forEach { t ->
                        add(OverflowItem("share-network", if (shareable.size == 1) "Share link" else "Share ${t.name} link", { onShareUploaded(t) }))
                    }
                    onPinnedChange?.let { add(OverflowItem(if (shot.pinned) "push-pin-fill" else "push-pin", if (shot.pinned) "Unpin" else "Pin", { it(!shot.pinned) })) }
                    discardItem?.let(::add)
                    add(OverflowItem("trash", "Delete shot", { askBeforeDelete { confirmDelete = true } }, danger = true))
                })
            }
            if (narrow) {
                Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        profileBlock(Modifier.weight(1f))
                        save()
                        menu()
                    }
                    beanBlock(Modifier.fillMaxWidth())
                }
            } else {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.Top) {
                    profileBlock(Modifier.weight(1f))
                    beanBlock(Modifier.width(264.dp))
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        save()
                        menu()
                    }
                }
            }
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
        Column(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                .onSizeChanged { paneHeightPx = it.height }
                .verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
        if (confirmDelete) {
            coffee.crema.ui.components.DeleteWithVisualizerDialog(
                text = { remote -> deleteText(shot, remote) },
                what = "shot",
                action = ConfirmAction.DeleteShot,
                remoteAvailable = remoteDeleteAvailable,
                onConfirm = { remote -> onDelete(remote); confirmDelete = false },
                onDismiss = { confirmDelete = false },
            )
        }
        if (changeBean) {
            coffee.crema.ui.components.BeanPickerDialog(
                beans = beans,
                roasters = roasters,
                currentBeanId = shot.bean?.beanId,
                onSelect = { onBeanChange(it); changeBean = false },
                onDismiss = { changeBean = false },
            )
        }
        if (runSection != null && runActions != null) coffee.crema.ui.recipes.RunSectionCard(runSection, runActions, phone = false)
        if (isBrew) {
            // Brew rows (issue #10): six method-shaped tiles — Method / Time /
            // Dose / Water|Yield / Ratio / Temp. No peak-anything: there is no
            // machine telemetry to peak.
            val espressoRow = method == "espresso"
            // FlowRow sized by the detail pane it gets: 3×2 on a narrow pane
            // (7" landscape ≈ 500dp), 6×1 when wide.
            BoxWithConstraints(Modifier.fillMaxWidth()) {
                val perRow = if (maxWidth < 600.dp) 3 else 6
                FlowRow(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                    maxItemsInEachRow = perRow,
                ) {
                    val out = if (espressoRow) shot.yieldG else shot.waterG ?: shot.yieldG
                    val mOut = convertWeight(out, weightUnit)
                    MetricCard("Method", coffee.crema.brew.methodShortLabel(method), null, Modifier.weight(1f), isText = true)
                    MetricCard("Time", if (shot.durationMs > 0) formatShotDuration(shot.durationMs) else "—", null, Modifier.weight(1f))
                    MetricCard("Dose", shot.doseG?.let { fmt("%.1f", it.toDouble()) } ?: "—", shot.doseG?.let { "g" }, Modifier.weight(1f))
                    MetricCard(if (espressoRow) "Yield" else "Water", mOut.value, out?.let { mOut.unit }, Modifier.weight(1f))
                    MetricCard("Ratio", shotRatio(shot) ?: "—", null, Modifier.weight(1f), isText = true)
                    MetricCard("Temp", shot.brewTempC?.let { fmt("%.0f", it.toDouble()) } ?: "—", shot.brewTempC?.let { "°C" }, Modifier.weight(1f))
                }
            }
            // Manual rows keep their user-entered facts editable — steppers in
            // one wrapping row (the QC idiom), re-settling the bag on dose.
            if (manual && onManualDateChange != null) {
                BrewDateEditor(
                    completedAtMs = shot.completedAtMs,
                    onCommit = onManualDateChange,
                    onRefused = onManualDateRefused,
                    modifier = Modifier.widthIn(max = 280.dp),
                )
            }
            if (manual && (onManualDoseChange != null || onManualWaterChange != null || onManualTempChange != null || onManualTimeChange != null)) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    onManualDoseChange?.let { commit ->
                        CremaStepper(
                            commitAsTyped = true,
                            label = "Dose",
                            value = (shot.doseG ?: 0f).toDouble(),
                            unit = "g",
                            onChange = { commit(it.toFloat().takeIf { v -> v > 0f }) },
                            step = 0.5,
                            min = 0.0,
                            max = 200.0,
                        )
                    }
                    onManualWaterChange?.let { commit ->
                        CremaStepper(
                            commitAsTyped = true,
                            label = if (espressoRow) "Yield" else "Water",
                            value = ((if (espressoRow) shot.yieldG else shot.waterG) ?: 0f).toDouble(),
                            unit = "g",
                            onChange = { commit(it.toFloat().takeIf { v -> v > 0f }) },
                            step = if (espressoRow) 1.0 else 10.0,
                            min = 0.0,
                            max = 2000.0,
                            fmt = { fmt("%.0f", it) },
                        )
                    }
                    onManualTempChange?.let { commit ->
                        CremaStepper(
                            commitAsTyped = true,
                            label = "Temp",
                            value = (shot.brewTempC ?: 0f).toDouble(),
                            unit = "°C",
                            onChange = { commit(it.toFloat().takeIf { v -> v > 0f }) },
                            step = 1.0,
                            min = 0.0,
                            max = 100.0,
                            fmt = { fmt("%.0f", it) },
                        )
                    }
                    onManualTimeChange?.let { commit ->
                        CremaStepper(
                            commitAsTyped = true,
                            label = "Time",
                            value = (shot.durationMs / 1000L).toDouble(),
                            unit = null,
                            onChange = { commit((it * 1000).toLong().takeIf { v -> v > 0L }) },
                            step = 5.0,
                            min = 0.0,
                            max = 86_400.0,
                            fmt = { coffee.crema.brew.formatClock((it * 1000).toLong()) },
                        )
                    }
                }
            }
            // A guided session draws its weight curve with stage bands; a
            // manual log shows no chart region at all — the pane tightens up.
            val series = full?.brewSeries
            if (shot.hasBrewSeries || (series != null && series.samples.isNotEmpty())) {
                val paneH = with(androidx.compose.ui.platform.LocalDensity.current) { paneHeightPx.toDp() }
                // Full 300dp where it fits; on a short pane, the pane's height
                // (so the whole chart can sit in view), floored for legibility.
                val chartH = if (paneHeightPx == 0) 300.dp else (paneH - 16.dp).coerceIn(160.dp, 300.dp)
                Surface(
                    modifier = Modifier.height(chartH).fillMaxWidth(),
                    shape = MaterialTheme.shapes.medium,
                    color = MaterialTheme.colorScheme.surfaceContainer,
                ) {
                    if (series != null && series.samples.isNotEmpty()) BrewSessionCanvas(series, Modifier.fillMaxSize().padding(8.dp))
                    else coffee.crema.ui.components.ChartLoading(loading, Modifier.fillMaxSize())
                }
            }
        } else {
        // Metric tiles — 7-up grid of recessed cards (PWA .hi-metrics / .hi-metric).
        // Peaks from the row's summary (#310 P4a), so the tiles show before the curve loads.
        val peakWt = shot.summary.peakWeight
        val samples = full?.samples.orEmpty()
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            val mPeakP = convertPressure(shot.peakPressure, pressureUnit)
            val mPeakT = convertTemp(shot.peakTemp, tempUnit)
            val mPeakWt = convertWeight(peakWt, weightUnit)
            val mYield = convertWeight(shot.yieldG, weightUnit)
            MetricCard("Time", fmt("%.0f", shot.durationMs / 1000.0), "s", Modifier.weight(1f))
            MetricCard("Peak pressure", mPeakP.value, shot.peakPressure?.let { mPeakP.unit }, Modifier.weight(1f))
            MetricCard("Peak temp", mPeakT.value, shot.peakTemp?.let { mPeakT.unit }, Modifier.weight(1f))
            MetricCard("Peak wt", mPeakWt.value, peakWt?.let { mPeakWt.unit }, Modifier.weight(1f))
            val est = shot.shownEstimateG?.let { convertWeight(it, weightUnit) }
            if (est != null) {
                MetricCard("Yield est.", est.value, est.unit, Modifier.weight(1f))
            } else {
                MetricCard("Yield", mYield.value, shot.yieldG?.let { mYield.unit }, Modifier.weight(1f))
            }
            MetricCard("Ratio", shotRatio(shot) ?: "—", null, Modifier.weight(1f), isText = true)
            MetricCard("Samples", shot.summary.sampleCount?.let { "$it" } ?: "—", null, Modifier.weight(1f))
        }
        shot.scaleStopLine()?.let {
            Text(
                it,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.testTag("scale-stop"),
            )
        }
        // The pour's averages (#299), beside the peaks; nothing without a pour.
        pourAverageLine(pourAverages, pressureUnit, tempUnit)?.let {
            Text(
                "Pour average $it",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        // The flow multiplier the shot ran with (#673), and what flow
        // calibration made of the shot (#674).
        flowLine(MaterialTheme.typography.labelMedium, MaterialTheme.colorScheme.onSurfaceVariant)
        // The learned retention behind the estimate (#675).
        shot.estimateModelLine(weightUnit, estimateSuffix)?.let {
            Text(
                it,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.testTag("estimate-model"),
            )
        }
        Surface(
            // Fixed height inside the scrolling pane — the chart's dominant,
            // pre-quality-card size (it was weight(1f) before the card ate it).
            modifier = Modifier.height(400.dp).fillMaxWidth(),
            shape = MaterialTheme.shapes.medium,
            color = MaterialTheme.colorScheme.surfaceContainer,
        ) {
            if (loading) {
                coffee.crema.ui.components.ChartLoading(true, Modifier.fillMaxSize())
            } else if (samples.isEmpty()) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Text(
                        if (shot.summary.sampleCount == null || full == null) "This shot's telemetry couldn't be read." else "No telemetry recorded for this shot.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            } else {
                // Fixed archival set (see HISTORY_CHART_CHANNELS), not the QC
                // live-chart selection.
                Column {
                    ShotChartLegend(samples, Modifier.padding(start = 12.dp, end = 12.dp, top = 10.dp), stepLines)
                    val units = ChartUnits(weightUnit, tempUnit, pressureUnit)
                    EnlargeableChart(Modifier.weight(1f).fillMaxWidth(), scrubbable = true) { m ->
                        InspectableShotChart(
                            samples,
                            units,
                            m.padding(start = 4.dp, end = 8.dp, top = 8.dp, bottom = 4.dp),
                            stepLines.drawn,
                        )
                    }
                }
            }
        }
        }
        // Shot quality — the core's analysis over the stored telemetry, right
        // below the chart it describes. Absent (null) for thin/legacy shots.
        if (quality != null) ShotQualityCard(quality)
        if (stepLines.steps.isNotEmpty()) StepsCard(stepLines.steps)
        // The fields reset to the saved values after a Save or Discard.
        androidx.compose.runtime.key(edits?.generation) {
        // The rating on its own line; under it Grind and Dose side by side
        // (X43 second layout), the dose only on a machine shot (a brew log's
        // dose is one of its facts). Every edit waits for Save.
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Eyebrow("Rating")
            CremaStarRating(shot.rating ?: 0, onChange = onRatingChange)
        }
        toMatchRow()
        coffee.crema.ui.components.ShotGrindDoseRow(
            grind = {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Eyebrow("Grind")
                    coffee.crema.ui.components.ShotGrindStepper(shot, grinders, onGrindChange)
                }
            },
            dose = if (!isBrew && stored != null && onDoseChange != null) {
                { coffee.crema.ui.components.ShotDoseStepper(stored, shot, weightUnit, onDoseChange) }
            } else {
                null
            },
            tds = if (stored != null && onTdsChange != null) {
                { coffee.crema.ui.components.ShotTdsField(stored, shot, edits?.draftFor(stored.id)?.tds, onTdsChange) }
            } else {
                null
            },
        )
        // The grinder's speed (grinder-ble §4.2), on variable-speed grinders.
        coffee.crema.ui.components.ShotRpmField(shot, grinders, onGrindRpmChange)
        // What the connected grinder said (§7): "From Motto 80 · 700 rpm …", "Edited (grinder said 480)".
        coffee.crema.ui.components.ShotGrinderObservedLine(shot)
        // The grinder the shot names (N7): its id follows the name through the core.
        val grinderNames = remember(grinders) { grinders.filter { it.archivedAt == null && it.deletedAt == null }.map { it.name } }
        coffee.crema.ui.components.ShotGrinderField(shot.id, shot.grinderModel, grinderNames, onGrinderChange)
        ShotPeopleFields(
            shotId = shot.id,
            barista = shot.barista,
            drinker = shot.drinker,
            baristaNames = baristaNames,
            drinkerNames = drinkerNames,
            onChange = onPersonChange,
        )
        CremaTextField(
            value = notesText,
            onValueChange = onNotesChange,
            label = "Tasting notes",
            placeholder = "How did it taste?",
            singleLine = false,
            minLines = 2,
            modifier = Modifier.fillMaxWidth(),
        )
        // The forward-looking half of the journal: what to change on the
        // NEXT shot. Surfaces on the Brew dial-in card when this bag is
        // selected again — the reason it is a separate field from notes.
        CremaTextField(
            value = nextPlanText,
            onValueChange = onNextPlanChange,
            label = "Next time",
            placeholder = if (shot.isBrewLog) "What will you change next time?" else "What will you change next shot?",
            singleLine = false,
            minLines = 2,
            modifier = Modifier.fillMaxWidth(),
        )
        // The shot's own tags (#626), under the notes as on web.
        onTagsChange?.let { change ->
            coffee.crema.ui.components.ShotTagsField(shot.tags, tagSuggestions, change, Modifier.fillMaxWidth(), onTyping = onTagsTyping)
        }
        // Privacy moves BELOW the notes with its label restored (user
        // direction) — the per-shot Visualizer visibility override: with no
        // override the chip matching the Settings → Sharing default is
        // highlighted; tapping a chip pins this shot; tapping the pinned chip
        // reverts to the default.
        // Brew Log rows never upload (issue #10), so no Visualizer privacy.
        if (!isBrew) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Eyebrow("Privacy")
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                listOf("public" to "Public", "unlisted" to "Unlisted", "private" to "Private").forEach { (v, label) ->
                    PrivacyChip(
                        label,
                        on = shot.privacy == v || (shot.privacy == null && defaultPrivacy == v),
                    ) { onPrivacyChange(if (shot.privacy == v) null else v) }
                }
            }
        }
        }
        }
    }
}

// One privacy pill (web .hi-privacy-chip): ghost border, copper wash when on.
@Composable
private fun PrivacyChip(label: String, on: Boolean, onClick: () -> Unit) {
    Box(
        Modifier
            .clip(RoundedCornerShape(999.dp))
            .background(if (on) MaterialTheme.colorScheme.primary.copy(alpha = 0.10f) else androidx.compose.ui.graphics.Color.Transparent)
            .border(
                1.dp,
                if (on) MaterialTheme.colorScheme.primary.copy(alpha = 0.55f) else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.14f),
                RoundedCornerShape(999.dp),
            )
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 4.dp),
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 11.sp),
            color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
            // A pill never wraps ("Priv/ate" on a squeezed 7" pane) — it either
            // fits or the FlowRow above moves the whole cluster down a line.
            maxLines = 1,
            softWrap = false,
        )
    }
}

@Composable
private fun MetricCard(label: String, value: String, unit: String?, modifier: Modifier = Modifier, isText: Boolean = false) {
    // PWA .hi-metric tile: recessed card, 9px caps label, mono 15px value + 10px unit.
    // The Ratio renders as copper sans text (.hi-metric-v.is-text).
    Column(
        modifier
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.surfaceContainer)
            .padding(horizontal = 8.dp, vertical = 9.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Text(
            label.uppercase(),
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp, fontWeight = FontWeight.Bold, letterSpacing = 0.2.sp),
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.42f),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (isText) {
            Text(value, style = TextStyle(fontFamily = HankenGrotesk, fontSize = 13.sp), color = MaterialTheme.colorScheme.primary, maxLines = 1)
        } else {
            CremaValueUnit(value, unit, valueSize = 15.sp, unitSize = 10.sp)
        }
    }
}

private fun shotRatio(shot: ShotMeta): String? =
    // Method-aware (issue #10): espresso speaks yield-out, filter methods
    // water-in — the core's ratio_for_method, which the web's ratioLabel
    // also calls.
    shot.methodRatioLabel()

/** A replayed capture's mark in History (#488 batch 6): kept, never uploaded. */
internal const val REPLAY_MARK = "replay"

/** The delete confirmation's body: a pinned shot says so (#311). */
/** The name a Delete shot confirm gives a shot: its profile, or a brew's recipe or method. */
internal fun shotDeleteName(shot: ShotMeta): String {
    val method = shot.methodOf
    return if (method != null) {
        shot.recipeName ?: methodLabel(method)
    } else {
        shot.profileName?.trim()?.takeIf { it.isNotEmpty() } ?: coffee.crema.history.UNTITLED_SHOT
    }
}

/** The Delete shot words (X44): the shot named by its profile (or method), date and time. */
internal fun deleteText(shot: ShotMeta, remote: Boolean, nowMs: Long = System.currentTimeMillis()): coffee.crema.core.ConfirmText =
    coffee.crema.ui.deleteShotText(
        name = shotDeleteName(shot),
        whenText = shot.completedAtMs.takeIf { it > 0 }?.let { coffee.crema.ui.shotWhen(it, nowMs) },
        pinned = shot.pinned,
        remote = remote,
    )

/** "Type at least 3 letters" under a search box holding 1 or 2 (#310 SPEC §5, owner question 3). */
@Composable
internal fun SearchTooShortHint(query: String, modifier: Modifier = Modifier) {
    val t = query.trim()
    if (t.isEmpty() || coffee.crema.history.searchText(t).isNotEmpty()) return
    Text(
        "Type at least ${coffee.crema.history.MIN_SEARCH_CHARS} letters",
        style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = modifier.padding(start = 12.dp, top = 2.dp),
    )
}

/**
 * "Hidden by your filters · Clear" (X6, #629): a shot opened from elsewhere
 * shows in the detail while the filters keep it out of the list. Clear resets
 * every filter, so the list shows it. Web shows the same note.
 */
@Composable
fun HiddenByFiltersNote(onClear: () -> Unit, modifier: Modifier = Modifier) {
    Row(
        modifier.testTag("history-hidden-note"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        PhIcon("funnel", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(
            "Hidden by your filters",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.weight(1f, fill = false),
        )
        CremaButton(onClick = onClear, variant = CremaButtonVariant.Text, label = "Clear")
    }
}
