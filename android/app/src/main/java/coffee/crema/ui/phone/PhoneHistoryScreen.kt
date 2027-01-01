package coffee.crema.ui.phone

import coffee.crema.core.ConfirmAction
import coffee.crema.ui.STEP_LINES
import coffee.crema.ui.components.StepsCard
import coffee.crema.ui.recipes.historyShotTime
import coffee.crema.ui.liveGrinders
import coffee.crema.ui.screens.StepLines
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import coffee.crema.ui.fmt
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.history.ShotMeta
import coffee.crema.history.StoredShot
import coffee.crema.history.ShotRow as HistoryRow
import coffee.crema.history.hasBrewSeries
import coffee.crema.history.estimateLabel
import androidx.compose.ui.platform.testTag
import coffee.crema.history.estimateModelLine
import coffee.crema.history.scaleStopLine
import coffee.crema.history.shownEstimateG
import coffee.crema.core.daysOffRoast as coreDaysOffRoast
import coffee.crema.ui.freshnessColor
import coffee.crema.brew.methodIcon
import coffee.crema.brew.methodLabel
import coffee.crema.history.beanGrindLine
import coffee.crema.history.beanLabel
import coffee.crema.history.effectiveGrindSetting
import coffee.crema.history.formatShotDuration
import coffee.crema.history.grindLabel
import coffee.crema.ui.components.ShotPeopleFields
import coffee.crema.history.recentNames
import coffee.crema.history.isManualLog
import coffee.crema.history.methodOf
import coffee.crema.history.methodRatioLabel
import coffee.crema.history.shotTitle
import coffee.crema.ui.brewlog.BrewDateEditor
import coffee.crema.ui.brewlog.RowMethodMark
import coffee.crema.ui.brewlog.BrewSessionCanvas
import coffee.crema.ui.brewlog.BrewSparkChart
import coffee.crema.ui.phone.components.CremaNewFab
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.historyListKey
import coffee.crema.ui.rememberListBool
import coffee.crema.ui.rememberListOptString
import coffee.crema.ui.rememberListString
import coffee.crema.ui.rememberListStrings
import coffee.crema.ui.convertPressure
import coffee.crema.ui.convertTemp
import coffee.crema.ui.flowMultiplierLine
import coffee.crema.ui.pourAverageLine
import coffee.crema.ui.convertWeight
import coffee.crema.ui.formatRatio
import coffee.crema.ui.relativeAgo
import coffee.crema.ui.components.*
import coffee.crema.ui.phone.components.*
import coffee.crema.ui.compare.ComparePhoneScreen
import coffee.crema.ui.compare.PhoneSelectBar
import coffee.crema.ui.compare.PhoneSelectHint
import coffee.crema.ui.compare.RowCheck
import coffee.crema.ui.compare.rememberCompareSelection
import coffee.crema.ui.screens.ChartUnits
import coffee.crema.ui.screens.DetailLegend
import coffee.crema.ui.screens.EnlargeableChart
import coffee.crema.ui.screens.InspectableShotChart
import coffee.crema.ui.screens.ShotChartLegend
import coffee.crema.ui.screens.historySortKeys
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import coffee.crema.ui.UploadTarget
import coffee.crema.ui.uploadMenuEntry
import coffee.crema.ui.viewableTargets
import coffee.crema.ui.shareableTargets
import coffee.crema.ui.openUploadedCopy
import coffee.crema.history.isBrewLog
import coffee.crema.ui.UploadPip
import coffee.crema.ui.uploadPipFor
import coffee.crema.ui.shareUploadedLink
import coffee.crema.ui.recipes.runRowRoom

/*
 * PhoneHistoryScreen — the handset shot log (port of
 * prototype/phone/phone-history.jsx), wired to LIVE state.
 *
 * The tablet's list-detail pane collapses: a day-grouped shot list; tapping a
 * row PUSHES a full-screen detail (chart + metrics + rating + privacy + notes)
 * as INTERNAL state — the bottom bar stays, the back arrow (and system back)
 * return to the list.
 */
@Composable
fun PhoneHistoryScreen(
    vm: MainViewModel,
    onNav: (String) -> Unit,
    onConnect: (String) -> Unit,
) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val matchMarks by vm.matchMarks.collectAsStateWithLifecycle()
    // The open detail, the search and every filter / sort live in the hoisted
    // ListMemory (issue #123; saveable): the pushed Log-brew route ("Log
    // again") keeps this entry on the back stack and Cancel should land back on
    // the brew's detail, and a tab switch or host swap must not reset the log.
    // The filters are shared with the tablet's History.
    var detailId by rememberListOptString("history/detail")
    // A shot with unsaved edits from the tablet's pane (a resize or a rotation
    // across the breakpoint) opens here with its edits: the swap neither drops
    // them nor asks (PR #1014 review 9).
    @Suppress("UNUSED_VARIABLE")
    val adoptedDraftShotId = remember {
        vm.shotEdits.draft?.shotId?.takeIf { id -> vm.shotEdits.unsaved(ui.history[id]) }?.also { detailId = it }
    }
    var query by rememberListString("history/query", "")
    var searchOpen by rememberListBool("history/searchOpen", false)
    var profileFilter by rememberListOptString("history/profile")
    var pinnedOnly by rememberListBool("history/pinned", false)
    // All · Shots · Recipes (recipes-unified §4.6).
    var chipName by rememberListString("history/chip", coffee.crema.core.HistoryChip.ALL.name)
    val chip = coffee.crema.ui.historyChipOf(chipName)
    // Bean filter — scope the log to one bag (bean-workflow-unify §B).
    var beanFilter by rememberListOptString("history/bean")
    var range by rememberListString("history/range", "all")
    var sort by rememberListString("history/sort", "date")
    var sortDesc by rememberListBool("history/sortDesc", true) // newest / highest first
    var exportSheet by remember { mutableStateOf(false) }
    // Brew Log (issue #10): the method filter + the Log-brew form.
    var methodFilter by rememberListOptString("history/method")
    // Tag filters (#310 A2, owner question 2; several since #627): a shot
    // carries every one, its own tags, else its bag's.
    var tagFilters by rememberListStrings("history/tags", legacyKey = "history/tag")
    // A shot opened from elsewhere that the filters may hide (X6, #629): the
    // list notes it until a filter changes.
    var openedShotId by remember { mutableStateOf<String?>(null) }
    // A row the list scrolls to once it shows (a deep link's shot, after its detail).
    var reveal by remember { mutableStateOf<String?>(null) }
    // The form itself is the pushed `log-brew` route over a VM-held draft
    // (it survives rotation and the phone↔tablet swap).
    val openLogBrew: (ShotMeta?) -> Unit = { prefill ->
        vm.openLogBrew(coffee.crema.ui.brewlog.BrewLogOwner.HISTORY, prefill = prefill)
        onNav(coffee.crema.ui.brewlog.LOG_BREW_ROUTE)
    }
    // Compare: select 2–5 shots, then push the full-screen overlay (HistoryCompareHooks).
    val sel = rememberCompareSelection()
    var compareOpen by remember { mutableStateOf(false) }

    LaunchedEffect(query, range, profileFilter, beanFilter, methodFilter, tagFilters, pinnedOnly) { openedShotId = null }
    // Brew's "Last shot" peek deep-links here: open that shot's detail, with
    // the filters as they are (X6, #629). After the reset above, so it holds.
    val pendingGuard = coffee.crema.ui.components.LocalLeaveGuard.current
    LaunchedEffect(ui.pendingHistoryShotId) {
        ui.pendingHistoryShotId?.let { id ->
            vm.consumePendingHistoryShot()
            val go = {
                detailId = id
                openedShotId = id
                reveal = id
            }
            // Another shot over a detail with unsaved edits asks first (X43).
            val open = detailId?.let { ui.history[it] }
            if (id != detailId && vm.shotEdits.unsaved(open) && pendingGuard != null) pendingGuard.leaveThen(go) else go()
        }
    }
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
    val launchSave: (String, String?) -> Unit = { name, content ->
        if (content != null) { pendingExport = content; saveLauncher.launch(name) }
    }
    // An export reads each shot whole first (#310 P4a), off the main thread.
    val exportScope = rememberCoroutineScope()
    // "Replayable captures (.zip)" (#645): the zip's bytes wait for the picker.
    // The picker opens first; the zip is written straight into its file (#885).
    val zipLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        if (uri != null) vm.exportShotCaptures(uri)
    }

    // Minute-bucketed (see HistoryScreen), and ticks by itself.
    val nowBucket = coffee.crema.ui.rememberMinuteBucket()
    val startOfDay = remember(nowBucket) {
        val cal = java.util.Calendar.getInstance()
        cal.timeInMillis = nowBucket
        cal.set(java.util.Calendar.HOUR_OF_DAY, 0); cal.set(java.util.Calendar.MINUTE, 0)
        cal.set(java.util.Calendar.SECOND, 0); cal.set(java.util.Calendar.MILLISECOND, 0)
        cal.timeInMillis
    }
    // The list, its stats, facets and day groups: from the history index, a
    // page at a time, or from the in-memory rows while it can't answer (#310 A2).
    val filters = coffee.crema.history.HistoryFilters(query, range, profileFilter, beanFilter, methodFilter, tagFilters, pinnedOnly, sort, sortDesc, nowBucket, chip)
    val dayEdges = if (sort == "date") coffee.crema.history.DayGroups.edges(startOfDay) else null
    val history = coffee.crema.ui.rememberHistoryList(vm, ui, filters, dayEdges)
    val filtered = history.list

    val detail = detailId?.let { id -> ui.history[id] }
    // Whether the open shot has a replayable capture (#645), off the main thread.
    val detailHasCapture by androidx.compose.runtime.produceState(false, detail?.id, ui.history.version) {
        value = detail?.id?.let { id -> kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) { vm.hasShotCapture(id) } } ?: false
    }

    val phoneLeaveGuard = coffee.crema.ui.components.LocalLeaveGuard.current
    // Save as recipe's Includes sheet; the recipe then opens in the pushed editor
    // (with one part only, the VM opens it without the sheet).
    val openRecipeEditor = { onNav(coffee.crema.ui.brewlog.RECIPE_EDIT_ROUTE) }
    coffee.crema.ui.recipes.SaveAsRecipeSheet(vm, onOpened = openRecipeEditor)
    coffee.crema.ui.recipes.UpdateRecipeSheet(vm.recipeUpdates)
    val updatable = coffee.crema.ui.recipes.rememberUpdatableRecipe(vm, detail, ui)
    val runSection = coffee.crema.ui.recipes.rememberRunSection(vm, detail, ui)
    if (detail != null) {
        BackHandler { detailId = null }
        PhoneShotDetail(
            vm = vm,
            stored = detail,
            tagSuggestions = history.facets.tags.map { it.first },
            uploadTargets = ui.sharing.uploadTargets[detail.id].orEmpty(),
            syncing = detail.id in ui.sharing.uploadingShotIds,
            defaultPrivacy = ui.visualizer.privacy,
            weightUnit = ui.weightUnit,
            tempUnit = ui.tempUnit,
            pressureUnit = ui.pressureUnit,
            onBack = { detailId = null },
            onDeleted = { detailId = null },
            onLoadOnBrew = { vm.loadProfileOnBrew(detail.profileName); onNav("brew") },
            // Leaving drops unsaved edits: ask before the dial-in is applied.
            onStartFromShot = {
                val go = { vm.startFromShot(detail.id); onNav("brew") }
                phoneLeaveGuard?.leaveThen(go) ?: go()
            },
            onExport = { exportScope.launch { vm.shotFile(detail.id)?.let { (name, text) -> launchSave(name, text) } } },
            hasCapture = detailHasCapture,
            onDownloadCapture = { exportScope.launch { vm.shotCaptureFile(detail.id)?.let { (name, text) -> launchSave(name, text) } } },
            onLogAgain = { openLogBrew(detail) },
            onSaveAsRecipe = { vm.startSaveAsRecipe(coffee.crema.ui.recipes.RecipeDocOwner.HISTORY, detail.id, openRecipeEditor) },
            runSection = runSection,
            runActions = coffee.crema.ui.recipes.RunSectionActions(
                shotTime = ui::historyShotTime,
                onOpenShot = { id ->
                    val go = { detailId = id }
                    phoneLeaveGuard?.leaveThen(go) ?: go()
                },
                // Only picks; asked first, so a refusal costs no unsaved edits.
                onMakeAgain = { id ->
                    val go = { if (vm.makeAgain(id)) onNav("brew") }
                    if (vm.mayMakeAgain(id)) phoneLeaveGuard?.leaveThen(go) ?: go()
                },
                updateRecipe = updatable,
                onUpdateRecipe = { vm.startRecipeUpdate(detail.id) },
                onEditRecipe = { vm.editRecipeDoc(coffee.crema.ui.recipes.RecipeDocOwner.HISTORY, it); openRecipeEditor() },
                onSaveAsRecipe = { vm.startSaveAsRecipe(coffee.crema.ui.recipes.RecipeDocOwner.HISTORY, detail.id, openRecipeEditor) },
                onTakeOut = { said -> vm.runTakeOut.start(detail, said) },
            ),
        )
        return
    }

    // Compare PUSHES full-screen (same idiom as detail); ComparePhoneScreen owns its
    // own back bar + channel selector + chart + legend cards.
    val compareRows = sel.picked.mapNotNull { id -> ui.history[id] }
    if (compareOpen && compareRows.size >= 2) {
        BackHandler { compareOpen = false }
        // Every selected shot loads whole first (SPEC §4: load all selected, then draw).
        val compareShots = coffee.crema.ui.rememberLoadedShots(compareRows, vm::loadShot)
        if (compareShots == null) {
            coffee.crema.ui.components.HistoryLoadingSkeleton(Modifier.fillMaxSize())
            return
        }
        Scaffold(containerColor = MaterialTheme.colorScheme.background) { inner ->
            Box(Modifier.padding(inner)) {
                ComparePhoneScreen(
                    shots = compareShots,
                    weightUnit = ui.weightUnit,
                    tempUnit = ui.tempUnit,
                    pressureUnit = ui.pressureUnit,
                    onBack = { compareOpen = false },
                )
            }
        }
        return
    }

    Scaffold(
        topBar = {
            if (sel.selecting) {
                CremaPhoneTopBar(title = "Select shots", actions = listOf(BarAction("x") { sel.cancel() }))
            } else {
                // Import / Export are separate bar actions — same pairing as the
                // Profiles and Beans top bars.
                CremaPhoneTopBar(
                    title = "History",
                    actions = listOf(
                        BarAction("magnifying-glass") { searchOpen = !searchOpen },
                        BarAction("upload-simple") { importLauncher.launch(arrayOf("application/json", "text/*", "*/*")) },
                        BarAction("download-simple") { exportSheet = true },
                        BarAction("gear-six") { onNav("settings") },
                    ),
                )
            }
        },
        bottomBar = { if (sel.selecting) PhoneSelectBar(sel, onCompare = { compareOpen = true }) },
        floatingActionButton = {
            // The Brew Log's manual-entry door (issue #10) — the same FAB
            // idiom as Beans and Profiles.
            if (!sel.selecting) {
                CremaNewFab("Log brew") { openLogBrew(null) }
            }
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { inner ->
        Column(Modifier.padding(inner).fillMaxSize()) {
            if (!ui.historyLoaded) {
                // Not loaded is not empty (#310 P3a): no empty state until the rows land.
                coffee.crema.ui.components.HistoryLoadingSkeleton(Modifier.fillMaxSize())
                return@Column
            }
            if (ui.history.isEmpty()) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    CremaEmptyState(
                        message = "No shots yet — pull one on Brew.",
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
                return@Column
            }

            // Stats strip (or, while selecting, the compare hint).
            if (sel.selecting) {
                PhoneSelectHint(Modifier.fillMaxWidth().padding(horizontal = CremaEdge, vertical = 6.dp))
            } else {
                coffee.crema.ui.HistoryChips(chip, { chipName = it.name }, Modifier.padding(horizontal = CremaEdge, vertical = 4.dp))
                PhoneStatsStrip(history.stats, ui.weightUnit)
            }

            if (!sel.selecting) {
                // Filter chips: per-profile pills, then the date dropdown + sort;
                // a compare entry pins to the right (web parity, same arrows icon).
                // Facets (#310 A2): each over the filter minus its own dimension.
                val byProfile = history.facets.profiles
                // The six most used, the selected one, then "More…" (X10, #643).
                val profileSplit = coffee.crema.history.profilePills(byProfile, profileFilter)
                val pinnedCount = history.facets.pinned
                val allCount = coffee.crema.ui.rememberChipTotal(vm, chip, ui.history.size, ui.history.version)
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    CremaFilterChipRow(
                        modifier = Modifier.weight(1f),
                        chips = buildList {
                            add(FilterChipSpec("all", "All", allCount))
                            // Pinned shots, once there are any (or while the filter is on).
                            if (pinnedCount > 0 || pinnedOnly) add(FilterChipSpec("pinned", "Pinned", pinnedCount))
                            profileSplit.pills.forEach { (name, count) -> add(FilterChipSpec("p:$name", name, count)) }
                        },
                        selected = when {
                            pinnedOnly -> "pinned"
                            else -> profileFilter?.let { "p:$it" } ?: "all"
                        },
                        onSelect = { id ->
                            when {
                                id == "all" -> { profileFilter = null; pinnedOnly = false }
                                id == "pinned" -> { profileFilter = null; pinnedOnly = true }
                                id.startsWith("p:") -> { profileFilter = id.removePrefix("p:"); pinnedOnly = false }
                            }
                        },
                        trailing = {
                            if (profileSplit.more.isNotEmpty()) {
                                CremaFilterDropdown(
                                    icon = "list-bullets",
                                    keys = buildList {
                                        add(SortKey("", "More…"))
                                        profileSplit.more.forEach { (name, count) -> add(SortKey("p:$name", "$name · $count")) }
                                    },
                                    selectedKey = "",
                                    onKeyChange = { k ->
                                        if (k.startsWith("p:")) { profileFilter = k.removePrefix("p:"); pinnedOnly = false }
                                    },
                                    modifier = Modifier.testTag("history-profile-more"),
                                )
                            }
                            // Method — the Brew Log filter (issue #10); only
                            // rendered once a second method exists.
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
                            // Bean — scope the log to one coffee, every bag of it
                            // (tablet parity); a deep-linked single bag leads.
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
                            // Tags (#310 A2): the shot's own, else its bag's; once any shot has one.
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
                            // Date range as a split dropdown (tablet parity) — the
                            // range pills crowded the profile chips out of the row.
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
                                    sortDesc = key !in setOf("profile", "bean")
                                },
                                onToggleDirection = { sortDesc = !sortDesc },
                            )
                        },
                    )
                    if (ui.history.size >= 2) {
                        IconButton(onClick = sel::enter) {
                            PhIcon("arrows-left-right", sizeDp = 20, tint = MaterialTheme.colorScheme.primary)
                        }
                    }
                }
            }

            AnimatedVisibility(visible = searchOpen && !sel.selecting) {
                Box(Modifier.padding(horizontal = CremaEdge, vertical = 6.dp)) {
                    androidx.compose.foundation.layout.Column {
                        CremaPhoneSearch(query = query, onQueryChange = { query = it }, placeholder = "Search profile, bean, notes")
                        // Search needs 3 characters (owner question 3); fewer filter nothing.
                        coffee.crema.ui.screens.SearchTooShortHint(query)
                    }
                }
            }

            // Catch-up strip (web "Upload N"): every shot missing from an enabled
            // destination, one tap. Hidden at zero.
            val missingUploads = ui.sharing.missingUploadTotal
            if (missingUploads > 0 && !sel.selecting) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = CremaEdge, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Text(
                        "$missingUploads shot(s) not uploaded everywhere",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                    )
                    CremaButton(
                        onClick = { vm.uploadMissing() },
                        variant = CremaButtonVariant.Tonal,
                        icon = "cloud-arrow-up",
                        enabled = !ui.sharing.catchUpBusy,
                        label = if (ui.sharing.catchUpBusy) "Uploading…" else "Upload $missingUploads",
                    )
                }
            }
            // The shot opened from elsewhere isn't in the list: the filters hide it (X6, #629).
            val openedListed by androidx.compose.runtime.produceState<Boolean?>(null, filtered, openedShotId, filtered.count) {
                value = openedShotId?.let { filtered.indexOf(it) != null }
            }
            if (openedShotId != null && openedListed == false && !sel.selecting) {
                coffee.crema.ui.screens.HiddenByFiltersNote(
                    onClear = {
                        query = ""; range = "all"; profileFilter = null; beanFilter = null
                        methodFilter = null; tagFilters = emptyList(); pinnedOnly = false
                    },
                    modifier = Modifier.fillMaxWidth().padding(horizontal = CremaEdge, vertical = 4.dp),
                )
            }
            // Day-grouped shot list (headers only under the date sort —
            // rating/name orders interleave days, so groups would repeat).
            // Its scroll position per filter (issue #123) lives in ListMemory,
            // so the detail / compare swaps above and the Log-brew route come
            // back to the same shot. Headers sit where the group counts put
            // them (SPEC §7: `group_counts`, arithmetic, no scan of the rows).
            val lead = if (ui.saveMethodPrompt != null) 1 else 0
            val count = filtered.count ?: 0
            val groups = history.groups?.takeIf { sort == "date" && it.sum() == count }
            // No groups yet, or not by date: one run of rows with no header.
            val layout = remember(groups, sortDesc, lead, count) {
                if (groups != null) coffee.crema.history.DayLayout(groups, descending = sortDesc, lead = lead)
                else coffee.crema.history.DayLayout.rowsOnly(count, lead)
            }
            val listState = coffee.crema.ui.rememberPagedListMemoryState(
                historyListKey(range, profileFilter, beanFilter, methodFilter, sort, sortDesc, tagFilters),
                count,
            ) { k ->
                when {
                    k == "save-method-prompt" -> 0.takeIf { lead > 0 }
                    k.startsWith(DAY_KEY) -> coffee.crema.history.DayGroups.LABELS.indexOf(k.removePrefix(DAY_KEY)).takeIf { it >= 0 }?.let(layout::itemOfHeader)
                    else -> filtered.indexOf(k)?.let(layout::itemOfRow)
                }
            }
            coffee.crema.ui.TrackVisibleRows(filtered, listState, layout::nearestRow)
            coffee.crema.ui.RevealRow(filtered, listState, if (detail == null) reveal else null, toItem = layout::itemOfRow) { reveal = null }
            val runRows = coffee.crema.ui.recipes.rememberRunRows(vm, filtered, listState, ui, layout::nearestRow)
            LazyColumn(
                state = listState,
                modifier = Modifier.weight(1f).fillMaxWidth(),
                contentPadding = PaddingValues(start = CremaEdge, end = CremaEdge, top = 4.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                items(layout.size, key = { i ->
                    when (val it = layout.itemAt(i)) {
                        coffee.crema.history.DayLayout.Item.Lead -> "save-method-prompt"
                        is coffee.crema.history.DayLayout.Item.Header -> DAY_KEY + coffee.crema.history.DayGroups.LABELS[it.group]
                        is coffee.crema.history.DayLayout.Item.Row -> filtered.keyAt(it.index)
                    }
                }) { i ->
                    when (val item = layout.itemAt(i)) {
                        // "Save 'X' as a method?" after an "Other…" log (one time).
                        coffee.crema.history.DayLayout.Item.Lead ->
                            coffee.crema.ui.brewlog.SaveMethodPromptCard(vm, Modifier.padding(bottom = 6.dp))
                        is coffee.crema.history.DayLayout.Item.Header -> Text(
                            coffee.crema.history.DayGroups.LABELS[item.group].uppercase(),
                            style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.5.sp, letterSpacing = 0.7.sp),
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(start = 2.dp, top = 12.dp, bottom = 4.dp),
                        )
                        is coffee.crema.history.DayLayout.Item.Row -> {
                            val shot = filtered.rowAt(item.index)
                            if (shot == null) {
                                // Not loaded yet: a placeholder, never "empty" (SPEC §7, rule 2).
                                coffee.crema.ui.HistoryRowSkeleton(60.dp)
                            } else {
                                PhoneShotRow(
                                    shot = shot,
                                    recipe = runRows[shot.id],
                                    linesKept = coffee.crema.ui.recipes.linesKept(shot),
                                    syncing = shot.id in ui.sharing.uploadingShotIds,
                                    pip = uploadPipFor(ui.sharing.uploadTargets[shot.id].orEmpty()),
                                    weightUnit = ui.weightUnit,
                                    toMatch = shot.id in matchMarks,
                                    selecting = sel.selecting,
                                    picked = sel.isPicked(shot.id),
                                    dimmed = sel.atCap(shot.id),
                                    onOpen = { if (sel.selecting) sel.toggle(shot.id) else detailId = shot.id },
                                )
                            }
                        }
                    }
                }
                if (filtered.count == 0) {
                    item {
                        CremaEmptyState("No shots match your filters.", modifier = Modifier.fillMaxWidth().padding(vertical = 24.dp))
                    }
                }
            }
        }
    }

    if (exportSheet) {
        CremaOverflowSheet(
            title = "Export as",
            items = listOf(
                SheetItem("download-simple", "All shots (.crema.jsonl)", sub = "Every shot, in Crema’s format. Web and Android import it.") {
                    exportScope.launch { launchSave("crema-history.crema.jsonl", vm.shotsJson(null)) }
                },
                SheetItem("funnel", "Current filter (.crema.jsonl)", sub = "Only the ${filtered.count ?: "…"} shot(s) the list shows now, in Crema’s format.") {
                    exportScope.launch { launchSave("crema-history-filtered.crema.jsonl", vm.shotsJson(filtered.ids())) }
                },
                SheetItem("file-text", "Community v2 (.jsonl)", sub = "Every shot, one JSON per line, portable across reaprime / Visualizer / de1app.") {
                    exportScope.launch { launchSave("crema-history.jsonl", vm.shotsJson(null, community = true)) }
                },
                SheetItem("file-code", "Replayable captures (.zip)", sub = "Per-shot raw BLE bytes. Shots without a capture are skipped.") {
                    exportScope.launch { if (vm.hasShotCaptures()) zipLauncher.launch("crema-captures.zip") }
                },
            ),
            onDismiss = { exportSheet = false },
        )
    }
}

/** A day header's list key: the prefix, then its label. */
private const val DAY_KEY = "day-"

// ── Stats strip (proto .ph-stats — 3-up) ─────────────────────────────────────
@Composable
private fun PhoneStatsStrip(stats: coffee.crema.core.BrewHistoryStats?, weightUnit: String) {
    // Scoped to the filtered set (issue 48), method-aware (issue #10): a mixed
    // set scopes the weight / ratio / time averages to espresso rows — the
    // "esp" tag says so. The Brew Log adds the count and "Beans used" (Σ dose,
    // the inventory number), so six tiles wrap by the width the strip gets:
    // 3×2 under 600dp (every phone), one row from 600dp (7" portrait).
    // Off the main thread (SPEC §5), the last result on screen meanwhile.
    // Worked out off the main thread (#310 A2: a query on the index, else over
    // the rows in memory); dashes until the first answer.
    val s = stats ?: coffee.crema.core.BrewHistoryStats(count = 0u, mixedMethods = false)
    fun scoped(label: String) = if (s.mixedMethods) "$label · esp" else label
    val nonEsp = s.mixedMethods || s.scopeMethod != null
    val beansUsed = convertWeight(s.beansUsedG?.toFloat(), weightUnit)
    val avgWt = convertWeight(s.avgWeightG?.toFloat(), weightUnit)
    val tiles: List<Pair<String, String>> = listOf(
        (if (nonEsp) "Brews" else "Shots") to (if (stats == null) "—" else "${s.count}"),
        "Beans used" to (s.beansUsedG?.let { "${beansUsed.value}${beansUsed.unit}" } ?: "—"),
        scoped("Avg weight") to (s.avgWeightG?.let { "${avgWt.value}${avgWt.unit}" } ?: "—"),
        scoped("Avg ratio") to (s.avgRatio?.let { fmt("1:%.1f", it) } ?: "—"),
        scoped("Avg time") to (s.avgTimeS?.let { formatShotDuration((it * 1000).toLong()) } ?: "—"),
        "Avg rating" to (s.avgRating?.let { fmt("%.1f★", it) } ?: "—"),
    )
    BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = CremaEdge, vertical = 4.dp)) {
        val perRow = if (maxWidth >= 600.dp) 6 else 3
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            tiles.chunked(perRow).forEach { row ->
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    row.forEach { (label, value) -> PhoneStatTile(label, value, Modifier.weight(1f)) }
                }
            }
        }
    }
}

@Composable
private fun PhoneStatTile(label: String, value: String, modifier: Modifier = Modifier) {
    Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer, modifier = modifier) {
        Column(
            Modifier.padding(horizontal = 14.dp, vertical = 11.dp),
            verticalArrangement = Arrangement.spacedBy(3.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                value,
                style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 19.sp, fontFeatureSettings = "tnum"),
                color = MaterialTheme.colorScheme.onSurface,
            )
            Text(
                label,
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.5.sp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

// ── Shot row (proto .ph-row) ─────────────────────────────────────────────────
@Composable
internal fun PhoneShotRow(
    shot: HistoryRow,
    /** What the row says about the recipe it came from; null = it came from none, or its run isn't read yet. */
    recipe: coffee.crema.core.RunRowView?,
    /** The lines it keeps room for under its name ([coffee.crema.ui.recipes.linesKept]). */
    linesKept: Int,
    syncing: Boolean,
    /** Cloud status across every enabled destination. */
    pip: UploadPip = UploadPip.Local,
    weightUnit: String,
    /** The shot to match for its coffee and profile: a target, where a pinned shot says so. */
    toMatch: Boolean = false,
    selecting: Boolean = false,
    picked: Boolean = false,
    dimmed: Boolean = false,
    onOpen: () -> Unit,
) {
    val tel = CremaTheme.telemetry
    Row(
        Modifier
            .fillMaxWidth()
            .then(if (dimmed) Modifier.alpha(0.4f) else Modifier)
            .clip(MaterialTheme.shapes.medium)
            .background(if (picked) MaterialTheme.colorScheme.primary.copy(alpha = 0.12f) else Color.Transparent)
            .then(if (picked) Modifier.border(1.5.dp, MaterialTheme.colorScheme.primary, MaterialTheme.shapes.medium) else Modifier)
            .clickable(enabled = !dimmed, onClick = onOpen)
            .padding(horizontal = 6.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (selecting) RowCheck(picked)
        // The sparkline slot: the row's stored spark (#310 P4a), drawn from the
        // DE1 telemetry or a guided brew's weight curve; else the method mark
        // tile (issue #10). A recipe's row wears its recipe's mark instead, as drawn.
        val spark = remember(shot.summary.spark) { coffee.crema.history.decodeSpark(shot.summary.spark) }
        val sparkModifier = Modifier
            .width(58.dp)
            .height(36.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.surfaceContainer)
        if (spark != null && recipe == null) {
            coffee.crema.ui.components.ShotSparkChart(
                spark = spark,
                insetDp = 3f,
                weightStroke = 1.2f,
                flowStroke = 1.2f,
                modifier = sparkModifier,
            )
        } else if (recipe != null) {
            coffee.crema.ui.brewlog.RowRecipeIcon(recipe, badgeDp = 30)
        } else {
            RowMethodMark(shot.methodOf)
        }
        val line = if (recipe != null) coffee.crema.ui.recipes.runRowLine(recipe, shot) else shot.beanGrindLine
        Column(
            Modifier.weight(1f).runRowRoom(linesKept, recipe?.parts, line, 2.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                val marks = (if (shot.isManualLog) " · logged" else "") + if (shot.pinned && !toMatch) " · pinned" else ""
                val nameStyle = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium)
                // A long name gives way to the target.
                Row(
                    Modifier.weight(1f).padding(end = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    if (recipe != null) {
                        coffee.crema.ui.recipes.RunRowTitle(recipe, marks, nameStyle, Modifier.weight(1f, fill = false))
                    } else {
                        Text(
                            coffee.crema.history.shotTitle(shot) + marks,
                            style = nameStyle,
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                    }
                    if (toMatch) coffee.crema.ui.components.ShotToMatchMark()
                }
                Text(
                    // Compact-relative per-row time (issue 43), replacing the HH:mm
                    // clock — matches tablet/web vocabulary. Day-section headers
                    // (dayLabel) keep the absolute date context.
                    relativeAgo(shot.completedAtMs),
                    style = TextStyle(fontFamily = JetBrainsMono, fontSize = 11.sp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            // Bean + the grind it was pulled at (issue #16); no line without either.
            val lineStyle = MaterialTheme.typography.bodySmall
            val lineColor = MaterialTheme.colorScheme.onSurfaceVariant
            if (linesKept > 0) {
                coffee.crema.ui.recipes.RunRowLines(recipe?.parts, line, lineStyle, lineColor)
            } else if (line != null) {
                Text(line, style = lineStyle, color = lineColor, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            // One glance-able journal line: the forward-looking plan when set,
            // else the tasting notes. Absent \u2192 no extra line (tablet parity).
            val snippet = shot.nextPlan?.trim()?.takeIf { it.isNotEmpty() }
                ?: shot.notes?.trim()?.takeIf { it.isNotEmpty() }
            if (snippet != null) {
                Text(
                    snippet.replace(Regex("\\s+"), " "),
                    style = MaterialTheme.typography.bodySmall.copy(
                        fontStyle = androidx.compose.ui.text.font.FontStyle.Italic,
                    ),
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.65f),
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                CremaStarRating(
                    shot.rating ?: 0,
                    starDp = 11,
                    emptyTint = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.3f),
                )
                val runTime = recipe?.time
                if (runTime != null) {
                    RowMono(runTime)
                } else {
                    RowMono(shotRatioLabel(shot) ?: "—")
                    // Filter brews speak water-in where espresso speaks yield
                    // (issue #10) — never a dash next to a 1:16 ratio.
                    val rowOut = if (shot.methodOf != null && shot.methodOf != "espresso") {
                        shot.waterG ?: shot.yieldG
                    } else {
                        shot.yieldG
                    }
                    RowMono(rowOut?.let { convertWeight(it, weightUnit).let { m -> "${m.value}${m.unit}" } } ?: shot.estimateLabel(weightUnit) ?: "—")
                    RowMono(if (shot.durationMs > 0) formatShotDuration(shot.durationMs).replace(" ", "") else "—")
                }
            }
        }
        when {
            // Brew-log rows never upload (issue #10), so they carry no cloud pip.
            shot.isBrewLog -> {}
            syncing -> CircularProgressIndicator(modifier = Modifier.size(14.dp), strokeWidth = 1.5.dp, color = MaterialTheme.colorScheme.primary)
            pip == UploadPip.Uploaded -> PhIcon("cloud-check", sizeDp = 16, tint = tel.success)
            pip == UploadPip.Partial -> PhIcon("cloud-arrow-up", sizeDp = 16, tint = androidx.compose.ui.graphics.Color(0xFFDBA764))
            else -> PhIcon("device-mobile", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.35f))
        }
    }
}

@Composable
private fun RowMono(text: String) {
    Text(
        text,
        style = TextStyle(fontFamily = JetBrainsMono, fontSize = 11.sp, fontFeatureSettings = "tnum"),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}


// ── Pushed detail (proto HistoryDetail) ──────────────────────────────────────
@Composable
private fun PhoneShotDetail(
    vm: MainViewModel,
    /** The shot as stored; the detail shows it with its pending edits ([shot]). */
    stored: HistoryRow,
    /** Tags used on other shots, the tags field's suggestions (#626). */
    tagSuggestions: List<String>,
    /** Cloud destinations + their state for this shot — one Upload row via [uploadMenuEntry]. */
    uploadTargets: List<UploadTarget>,
    syncing: Boolean,
    defaultPrivacy: String,
    weightUnit: String,
    tempUnit: String,
    pressureUnit: String,
    onBack: () -> Unit,
    onDeleted: () -> Unit,
    onLoadOnBrew: () -> Unit,
    /** Prefill Brew from this shot: profile + bag + grind + targets. */
    onStartFromShot: () -> Unit,
    onExport: () -> Unit,
    /** The shot has a replayable capture (#645); otherwise the item is greyed out. */
    hasCapture: Boolean = false,
    onDownloadCapture: () -> Unit = {},
    /** Brew rows (issue #10): re-open the Log-brew form seeded from this brew. */
    onLogAgain: (() -> Unit)? = null,
    /** Save as recipe (recipes-unified §6.1): the Includes sheet. */
    onSaveAsRecipe: (() -> Unit)? = null,
    /** The row's Recipe section (recipes-unified §4.6), and what its buttons do; null = not in a run. */
    runSection: coffee.crema.ui.recipes.RunSection? = null,
    runActions: coffee.crema.ui.recipes.RunSectionActions? = null,
) {
    val tel = CremaTheme.telemetry
    // Brew Log rows (issue #10).
    val method = stored.methodOf
    val isBrew = method != null
    val manual = stored.isManualLog
    var menu by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    // Every field edit waits in the shot's draft until Save (X43, amended
    // 2026-12-10): the detail shows the shot as Save would leave it, so the
    // ratio, the dose line and the rest read the pending values.
    val edits = vm.shotEdits
    val gen = edits.generation
    val draft = edits.draftFor(stored.id)
    val shot = edits.shown(stored)
    var changeBean by remember(shot.id) { mutableStateOf(false) }
    val context = androidx.compose.ui.platform.LocalContext.current
    // The shot whole (#310 P4a): its curve, recipe and brew series load with the detail.
    val load = coffee.crema.ui.rememberLoadedShot(stored, vm::loadShot)
    val full = (load as? coffee.crema.ui.ShotLoad.Ready)?.shot
    val loading = load is coffee.crema.ui.ShotLoad.Loading
    val samples = full?.samples.orEmpty()
    // Leaving with unsaved edits asks first, by Back, the bar's arrow, a tab
    // or Start from shot (LeaveGuard). A tab change leaves the detail open
    // behind it, so only Back closes it.
    val unsaved = edits.unsaved(stored)
    var leavingBack by remember(shot.id) { mutableStateOf(false) }
    LaunchedEffect(unsaved) { if (!unsaved) leavingBack = false }
    val confirmLeave = coffee.crema.ui.components.rememberConfirmLeave(
        dirty = unsaved,
        handleBack = false,
        onLeave = {
            edits.discard(stored.id)
            if (leavingBack) {
                leavingBack = false
                onBack()
            }
        },
    )
    val leave: () -> Unit = {
        if (unsaved) {
            leavingBack = true
            confirmLeave()
        } else {
            onBack()
        }
    }
    BackHandler(enabled = unsaved, onBack = leave)
    // Delete drops the edits too: it asks about them first, then the delete's own question.
    val leaveGuard = coffee.crema.ui.components.LocalLeaveGuard.current
    val askDelete: () -> Unit = {
        if (unsaved && leaveGuard != null) leaveGuard.leaveThen { confirmDelete = true } else confirmDelete = true
    }
    // A draft left from another shot (one opened from elsewhere) is dropped.
    LaunchedEffect(stored.id) { edits.draft?.takeIf { it.shotId != stored.id }?.let { edits.discard(it.shotId) } }

    Scaffold(
        topBar = {
            // The bar carries only the pull timestamp (a shot is an archival
            // record) — profile + bean live in the Brew strip card below,
            // the SAME shared component (issue #16 round 4).
            CremaPhoneBackBar(
                title = remember(shot.completedAtMs) {
                    java.text.SimpleDateFormat("MMM d · HH:mm", java.util.Locale.getDefault())
                        .format(java.util.Date(shot.completedAtMs))
                },
                onBack = leave,
                actions = {
                    // Save, always in the bar beside ⋮: greyed out until something differs.
                    Button(
                        onClick = { vm.saveShotEdits(stored.id) },
                        enabled = edits.saveable(stored),
                        modifier = Modifier.testTag(coffee.crema.ui.components.SHOT_SAVE_TAG),
                    ) { Text("Save") }
                    IconButton(onClick = { menu = true }) { PhIcon("dots-three-vertical", sizeDp = 20) }
                },
            )
        },
        bottomBar = {
            // Foot actions sit above the app bottom nav (proto .ph-dactions).
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = CremaEdge, vertical = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                if (isBrew) {
                    // Brew rows (issue #10): "Log again" is the dial-in loop's
                    // sibling — the machine prefill doesn't apply.
                    FilledTonalButton(
                        onClick = { onLogAgain?.invoke() },
                        shape = MaterialTheme.shapes.extraLarge,
                        modifier = Modifier.weight(1f).height(48.dp),
                    ) { PhIcon("arrow-counter-clockwise", sizeDp = 18); Spacer(Modifier.width(8.dp)); Text("Log again") }
                } else {
                    FilledTonalButton(
                        // The full dial-in leads (profile + bag + grind + targets);
                        // the profile-only reload moves to the overflow sheet.
                        onClick = onStartFromShot,
                        shape = MaterialTheme.shapes.extraLarge,
                        modifier = Modifier.weight(1f).height(48.dp),
                    ) { PhIcon("coffee", sizeDp = 18); Spacer(Modifier.width(8.dp)); Text("Start from shot") }
                }
                Button(
                    onClick = onExport,
                    shape = MaterialTheme.shapes.extraLarge,
                    modifier = Modifier.weight(1f).height(48.dp),
                ) { PhIcon("download-simple", sizeDp = 18); Spacer(Modifier.width(8.dp)); Text("Export shot") }
            }
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { inner ->
        Column(
            Modifier
                .padding(inner)
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = CremaEdge),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            // ── Profile / bean strip — Brew's card, verbatim (issue #16
            // round 4): title = the shot's profile (historical, not
            // switchable), meta = bean + the grind it was pulled at, and a
            // STATIC freshness pip (the bean's age at PULL time). Tapping
            // opens the beans-only swap dropdown to re-attribute.
            Box {
                val daysAtPull = remember(shot.id) {
                    coreDaysOffRoast(shot.bean?.roastedOn, null, null, shot.completedAtMs)?.toInt()
                }
                ProfileStrip(
                    title = when {
                        isBrew -> (shot.recipeName ?: methodLabel(method)) + if (manual) " · logged" else ""
                        else -> shot.profileName?.trim()?.takeIf { it.isNotEmpty() } ?: coffee.crema.history.UNTITLED_SHOT
                    },
                    beanLine = shot.beanLabel ?: "No bean",
                    // Bottom row: the grind this shot was pulled at + the
                    // grinder, fainter (tablet/web .bh-spec tier).
                    specLine = remember(shot.id, shot.grindSetting, shot.bean) {
                        listOfNotNull(
                            shot.grindLabel,
                            shot.bean?.grinder?.takeIf { it.isNotBlank() },
                        ).joinToString(" · ").ifBlank { null }
                    },
                    freshLabel = daysAtPull?.let { "${it}d off roast" },
                    freshColor = freshnessColor(false, shot.bean?.roastLevel?.toInt(), daysAtPull),
                    onClick = { changeBean = true },
                )
                if (changeBean) {
                    val ui by vm.ui.collectAsStateWithLifecycle()
                    coffee.crema.ui.components.BeanPickerDialog(
                        beans = ui.beans,
                        roasters = ui.roasters,
                        currentBeanId = shot.bean?.beanId,
                        onSelect = { vm.editShotBean(stored, it, gen); changeBean = false },
                        onDismiss = { changeBean = false },
                    )
                }
            }

            if (runSection != null && runActions != null) coffee.crema.ui.recipes.RunSectionCard(runSection, runActions, phone = true)

            // What ended each step, from the core, once per loaded shot; the
            // graph's step lines are the legend's switch, remembered.
            val steps = coffee.crema.ui.rememberOffMain(Triple(full, weightUnit, pressureUnit)) { full?.let(vm::shotSteps) }.orEmpty()
            val stepsOn by remember(vm) { vm.ui.map { STEP_LINES in it.chartChannels }.distinctUntilChanged() }
                .collectAsStateWithLifecycle(remember(vm) { STEP_LINES in vm.ui.value.chartChannels })
            val stepLines = StepLines(steps, stepsOn) { vm.toggleChartChannel(STEP_LINES, it) }

            // Chart card + legend. Brew rows (issue #10): a guided session
            // draws its weight curve with stage bands; a manual log shows no
            // chart card at all — the screen tightens up.
            val brewSeries = full?.brewSeries
            if (isBrew) {
                if (brewSeries != null && brewSeries.samples.isNotEmpty()) {
                    Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainer) {
                        Column(Modifier.padding(start = 6.dp, end = 10.dp, top = 10.dp, bottom = 6.dp)) {
                            Row(
                                Modifier.padding(start = 10.dp, bottom = 4.dp),
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                DetailLegend("WEIGHT", tel.weight)
                                DetailLegend("POUR RATE", tel.flow)
                                if (brewSeries.stageMarks.any { it.targetWaterG != null }) {
                                    PlannedDetailLegend()
                                }
                            }
                            BrewSessionCanvas(brewSeries, Modifier.fillMaxWidth().height(190.dp), showLegend = false)
                        }
                    }
                } else if (shot.hasBrewSeries) {
                    Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainer) {
                        coffee.crema.ui.components.ChartLoading(loading, Modifier.fillMaxWidth().height(190.dp))
                    }
                }
            } else {
            Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainer) {
                Column(Modifier.padding(start = 6.dp, end = 10.dp, top = 10.dp, bottom = 6.dp)) {
                    ShotChartLegend(samples, Modifier.padding(start = 10.dp, bottom = 4.dp), stepLines)
                    if (loading) {
                        coffee.crema.ui.components.ChartLoading(true, Modifier.fillMaxWidth().height(140.dp))
                    } else if (samples.isEmpty()) {
                        Box(Modifier.fillMaxWidth().height(140.dp), contentAlignment = Alignment.Center) {
                            Text(
                                if (shot.summary.sampleCount == null || full == null) "This shot's telemetry couldn't be read." else "No telemetry recorded for this shot.",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    } else {
                        val units = ChartUnits(weightUnit, tempUnit, pressureUnit)
                        EnlargeableChart(Modifier.fillMaxWidth().height(210.dp), scrubbable = true) { m ->
                            InspectableShotChart(samples, units, m, stepLines.drawn)
                        }
                    }
                }
            }
            }

            // 4-up metric strip (proto .ph-dmetrics). Brew rows swap the
            // machine peaks for the method-shaped facts (issue #10).
            if (isBrew) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    val out = if (method == "espresso") shot.yieldG else shot.waterG ?: shot.yieldG
                    val dOut = convertWeight(out, weightUnit)
                    DetailMetric(
                        if (shot.durationMs > 0) formatShotDuration(shot.durationMs) else "—",
                        "Time",
                        null,
                        Modifier.weight(1f),
                    )
                    DetailMetric(shot.doseG?.let { fmt("%.1fg", it.toDouble()) } ?: "—", "Dose", null, Modifier.weight(1f))
                    DetailMetric(out?.let { "${dOut.value}${dOut.unit}" } ?: "—", if (method == "espresso") "Yield" else "Water", tel.weight, Modifier.weight(1f))
                    DetailMetric(shotRatioLabel(shot) ?: "—", "Ratio", null, Modifier.weight(1f))
                }
            } else {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val dPeakP = convertPressure(shot.peakPressure, pressureUnit)
                val dPeakT = convertTemp(shot.peakTemp, tempUnit)
                val dYield = convertWeight(shot.yieldG, weightUnit)
                DetailMetric(fmt("%.0fs", shot.durationMs / 1000.0), "Time", null, Modifier.weight(1f))
                DetailMetric(shot.peakPressure?.let { dPeakP.value } ?: "—", "Peak ${dPeakP.unit}", tel.pressure, Modifier.weight(1f))
                DetailMetric(shot.peakTemp?.let { "${dPeakT.value}${dPeakT.unit}" } ?: "—", "Peak temp", tel.temp, Modifier.weight(1f))
                val est = shot.shownEstimateG?.let { convertWeight(it, weightUnit) }
                DetailMetric(
                    shot.yieldG?.let { "${dYield.value}${dYield.unit}" } ?: est?.let { "${it.value}${it.unit}" } ?: "—",
                    if (est != null) "Yield est." else "Yield", tel.weight, Modifier.weight(1f),
                )
            }
            shot.scaleStopLine()?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.fillMaxWidth().testTag("scale-stop"),
                    textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                )
            }
            // The pour's averages (#299), beside the peaks; nothing without a pour.
            val pourAverages = coffee.crema.ui.rememberOffMain(full) { full?.let(vm::pourAverages) }
            val pourAverage = pourAverageLine(pourAverages, pressureUnit, tempUnit)
            pourAverage?.let {
                Text(
                    "Pour average $it",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.fillMaxWidth(),
                    textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                )
            }
            // The learned retention behind the estimate (#675).
            shot.estimateModelLine(weightUnit, vm.flowCal.estimateSuffix(shot.estimateModelShots))?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.fillMaxWidth().testTag("estimate-model"),
                    textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                )
            }
            // The flow multiplier the shot ran with (#673), and what flow
            // calibration made of the shot (#674).
            val flowCalUi by vm.flowCal.ui.collectAsStateWithLifecycle()
            val uiNow by vm.ui.collectAsStateWithLifecycle()
            Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                coffee.crema.ui.components.FlowCalShotLineFor(
                    shotId = shot.id,
                    profileId = shot.profileId,
                    multiplier = shot.flowMultiplier,
                    flow = flowCalUi,
                    controller = vm.flowCal,
                    nameOf = { id -> uiNow.profiles.firstOrNull { it.id == id }?.name ?: "a profile" },
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            }
            // Manual rows keep their user-entered facts editable (issue #10) —
            // dose re-settles the bag through the credit/debit pair; brew time
            // and temp are editable too (web parity). Two-up from 360dp.
            if (manual) {
                val esp = method == "espresso"
                BrewDateEditor(
                    completedAtMs = shot.completedAtMs,
                    onCommit = { at -> vm.editShot(stored.id, gen) { it.copy(completedAtMs = at, dateRefused = false) } },
                    onRefused = { bad -> vm.editShotDateRefused(stored, bad, gen) },
                )
                val editors: List<@Composable (Modifier) -> Unit> = listOf(
                    { m ->
                        CremaStepper(
                            commitAsTyped = true,
                            label = "Dose",
                            value = (shot.doseG ?: 0f).toDouble(),
                            unit = "g",
                            onChange = { it.toFloat().takeIf { v -> v > 0f }?.let { v -> vm.editShotDose(stored, v, gen) } },
                            step = 0.5, min = 0.0, max = 200.0,
                            modifier = m, style = CremaStepperStyle.Boxed,
                        )
                    },
                    { m ->
                        CremaStepper(
                            commitAsTyped = true,
                            label = if (esp) "Yield" else "Water",
                            value = ((if (esp) shot.yieldG else shot.waterG) ?: 0f).toDouble(),
                            unit = "g",
                            onChange = {
                                it.toFloat().takeIf { f -> f > 0f }?.let { v ->
                                    vm.editShot(stored.id, gen) { d -> if (esp) d.copy(yieldG = v) else d.copy(waterG = v) }
                                }
                            },
                            step = if (esp) 1.0 else 10.0, min = 0.0, max = 2000.0,
                            fmt = { fmt("%.0f", it) },
                            modifier = m, style = CremaStepperStyle.Boxed,
                        )
                    },
                    { m ->
                        CremaStepper(
                            commitAsTyped = true,
                            label = "Time",
                            value = (shot.durationMs / 1000L).toDouble(),
                            onChange = { (it * 1000).toLong().takeIf { v -> v > 0L }?.let { v -> vm.editShot(stored.id, gen) { d -> d.copy(durationMs = v) } } },
                            step = 5.0, min = 0.0, max = 86_400.0,
                            fmt = { coffee.crema.brew.formatClock((it * 1000).toLong()) },
                            modifier = m, style = CremaStepperStyle.Boxed,
                        )
                    },
                    { m ->
                        CremaStepper(
                            commitAsTyped = true,
                            label = "Temp",
                            value = (shot.brewTempC ?: 0f).toDouble(),
                            unit = "°C",
                            onChange = { it.toFloat().takeIf { v -> v > 0f }?.let { v -> vm.editShot(stored.id, gen) { d -> d.copy(brewTempC = v) } } },
                            step = 1.0, min = 0.0, max = 100.0,
                            fmt = { fmt("%.0f", it) },
                            modifier = m, style = CremaStepperStyle.Boxed,
                        )
                    },
                )
                BoxWithConstraints(Modifier.fillMaxWidth()) {
                    val cols = if (maxWidth >= 360.dp) 2 else 1
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        editors.chunked(cols).forEach { row ->
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                row.forEach { e -> e(Modifier.weight(1f)) }
                            }
                        }
                    }
                }
            }

            // Shot quality — the core's analysis (Decenza port) over the stored
            // telemetry, below the chart + metrics it describes. Computed once per
            // shot; null (thin/legacy shot) renders nothing.
            val quality = coffee.crema.ui.rememberOffMain(full) { full?.let(vm::analyzeShotQuality) }
            if (quality != null) ShotQualityCard(quality)
            if (steps.isNotEmpty()) StepsCard(steps)

            // Rating + privacy + notes. Keyed on the draft's generation, so a
            // Save or Discard resets the fields to the saved values.
            androidx.compose.runtime.key(gen) {
            Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainer) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Eyebrow("Your rating")
                        CremaStarRating(
                            shot.rating ?: 0,
                            onChange = { r -> vm.editShot(stored.id, gen) { it.copy(rating = r) } },
                            touchDp = 34,
                        )
                    }
                    coffee.crema.ui.components.ShotToMatchRow(vm, stored, full)
                    // Grind and Dose side by side (X43 second layout; Dose
                    // wraps under Grind only when the two don't fit), each
                    // editable in place and waiting for Save. A logged brew's
                    // dose is one of its facts above, so it has no stepper here.
                    coffee.crema.ui.components.ShotGrindDoseRow(
                        grind = {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                Eyebrow("Grind")
                                val grinders by remember { vm.ui.map { it.grinders }.distinctUntilChanged() }.collectAsStateWithLifecycle(emptyList())
                                coffee.crema.ui.components.ShotGrindStepper(shot, grinders, { g, scale -> vm.editShotGrind(shot, g, scale, gen) })
                            }
                        },
                        dose = if (!isBrew) {
                            { coffee.crema.ui.components.ShotDoseStepper(stored, shot, weightUnit, { vm.editShotDose(stored, it, gen) }) }
                        } else {
                            null
                        },
                        tds = {
                            coffee.crema.ui.components.ShotTdsField(
                                stored,
                                shot,
                                edits.draftFor(stored.id)?.tds,
                                { t -> vm.editShot(stored.id, gen) { it.copy(tds = t) } },
                            )
                        },
                    )
                    // The grinder's speed and what the connected grinder said (grinder-ble §4.2, §7).
                    run {
                        val grinders by remember { vm.ui.map { it.grinders }.distinctUntilChanged() }.collectAsStateWithLifecycle(emptyList())
                        coffee.crema.ui.components.ShotRpmField(shot, grinders, { rpm -> vm.editShotRpm(shot, rpm, gen) })
                    }
                    coffee.crema.ui.components.ShotGrinderObservedLine(shot)
                    // The grinder the shot names (N7): its id follows the name through the core.
                    val grinderNames by remember(vm) { vm.ui.map { s -> s.liveGrinders.map { it.name } }.distinctUntilChanged() }
                        .collectAsStateWithLifecycle(emptyList())
                    coffee.crema.ui.components.ShotGrinderField(shot.id, shot.grinderModel, grinderNames, { name -> vm.editShotGrinder(stored, name, gen) })
                    // Only the name lists, recomputed when the history list changes
                    // — not a second collect of the whole UI state, which ticks
                    // with live telemetry and re-sorted the history each time.
                    val people by remember(vm) {
                        vm.ui
                            .map { it.history.baristaNames to it.history.drinkerNames }
                            .distinctUntilChanged()
                    }.collectAsStateWithLifecycle(
                        initialValue = remember(vm) { vm.ui.value.history.let { it.baristaNames to it.drinkerNames } },
                    )
                    ShotPeopleFields(
                        shotId = shot.id,
                        barista = shot.barista,
                        drinker = shot.drinker,
                        baristaNames = people.first,
                        drinkerNames = people.second,
                        onChange = { field, name ->
                            vm.editShot(stored.id, gen) {
                                if (field == "barista") it.copy(barista = coffee.crema.history.Edit(name)) else it.copy(drinker = coffee.crema.history.Edit(name))
                            }
                        },
                    )
                    CremaTextField(
                        value = draft?.notes ?: stored.notes.orEmpty(),
                        onValueChange = { t -> vm.editShot(stored.id, gen) { it.copy(notes = t) } },
                        label = "Tasting notes",
                        placeholder = "How did it taste?",
                        singleLine = false,
                        minLines = 3,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    // The forward-looking half of the journal: what to change
                    // on the NEXT shot. Surfaces on the Brew dial-in card when
                    // this bag is selected again (tablet parity).
                    CremaTextField(
                        value = draft?.nextPlan ?: stored.nextPlan.orEmpty(),
                        onValueChange = { t -> vm.editShot(stored.id, gen) { it.copy(nextPlan = t) } },
                        label = "Next time",
                        placeholder = if (shot.isBrewLog) "What will you change next time?" else "What will you change next shot?",
                        singleLine = false,
                        minLines = 2,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    // The shot's own tags (#626), under the notes as on web.
                    coffee.crema.ui.components.ShotTagsField(
                        shot.tags,
                        tagSuggestions,
                        { t -> vm.editShotTags(stored, t, gen) },
                        Modifier.fillMaxWidth(),
                        onTyping = { t -> vm.editShotTagsTyped(stored, t, gen) },
                    )
                    // No override (privacy == null) highlights the chip matching
                    // the Settings → Sharing default — no duplicated "Default · x"
                    // chip. Tapping a chip pins this shot; tapping the pinned chip
                    // reverts to following the default.
                    // Brew Log rows never upload (issue #10), so no Visualizer privacy.
                    if (!isBrew) Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Eyebrow("Privacy")
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            listOf("public" to "Public", "unlisted" to "Unlisted", "private" to "Private").forEach { (v, label) ->
                                PrivacyPill(
                                    label,
                                    on = shot.privacy == v || (shot.privacy == null && defaultPrivacy == v),
                                ) { vm.editShot(stored.id, gen) { it.copy(privacy = coffee.crema.history.Edit(if (shot.privacy == v) null else v)) } }
                            }
                        }
                    }
                }
            }
            }
            Spacer(Modifier.height(4.dp))
        }
    }

    if (menu) {
        // Discard changes drops every pending edit; greyed out with none.
        val discardItem = SheetItem(
            "x", coffee.crema.ui.components.DISCARD_CHANGES_LABEL,
            sub = if (unsaved) "Back to the saved shot" else "Nothing to discard",
            disabled = !unsaved,
        ) { edits.discard(shot.id) }
        // The Recipe section's ⋯, here on a phone.
        val recipeItems = if (runSection != null && runActions != null) {
            coffee.crema.ui.recipes.recipeMenu(runSection, runActions).map { SheetItem(it.icon, it.label) { it.onClick() } }
        } else {
            emptyList()
        }
        CremaOverflowSheet(
            title = shotTitle(shot) + " · " + remember(shot.completedAtMs) {
                java.text.SimpleDateFormat("HH:mm", java.util.Locale.getDefault()).format(java.util.Date(shot.completedAtMs))
            },
            items = buildList {
                if (isBrew) {
                    // Brew rows (issue #10): the machine + Visualizer actions
                    // don't apply — logged brews are local-only.
                    add(SheetItem("download-simple", "Download brew", sub = "Community v2 (.shot.json)") { onExport() })
                    recipeItems.forEach(::add)
                    onSaveAsRecipe?.takeIf { runSection == null }?.let { add(SheetItem("book-open", "Save as recipe…", sub = "Its method, dose, water and pours") { it() }) }
                    add(pinSheetItem(shot) { vm.setShotPinned(shot.id, it) })
                    add(SheetItem(divider = true))
                    add(discardItem)
                    add(SheetItem("trash", "Delete brew", danger = true) { askDelete() })
                    return@buildList
                }
                add(SheetItem("arrow-counter-clockwise", "Load profile only", sub = "Just this shot’s recipe, nothing else") { onLoadOnBrew() })
                recipeItems.forEach(::add)
                onSaveAsRecipe?.takeIf { runSection == null }?.let { add(SheetItem("book-open", "Save as recipe…", sub = "Its profile, dose and yield") { it() }) }
                add(SheetItem("download-simple", "Download shot", sub = "Community v2 (.shot.json)") { onExport() })
                // #645: the shot's raw BLE bytes, as web offers; greyed out without one.
                add(
                    SheetItem(
                        "file-code", "Download replayable capture",
                        sub = if (hasCapture) "Raw Bluetooth bytes for a replay (.jsonl)" else "No capture for this shot",
                        disabled = !hasCapture,
                    ) { onDownloadCapture() },
                )
                // One "Upload" row over every cloud destination (Visualizer,
                // Decent), naming the ones still missing the shot — a re-upload
                // once it is everywhere (Visualizer de-dupes by telemetry SHA;
                // Decent replaces its copy). Nothing connected → the row stays
                // VISIBLE but disabled with the way in (a hidden action is
                // undiscoverable). Then a "View on X" per destination that has it.
                if (!syncing) {
                    val entry = uploadMenuEntry(uploadTargets)
                    add(SheetItem("cloud-arrow-up", entry.title, sub = entry.sub, disabled = !entry.enabled) { vm.uploadShotTo(stored, entry.targets) })
                }
                viewableTargets(uploadTargets).forEach { t ->
                    add(SheetItem("arrow-square-out", "View on ${t.name}") { openUploadedCopy(context, t) })
                }
                // Share = the PUBLIC link to an uploaded copy, via the system share
                // sheet — only for destinations that have one.
                val shareable = shareableTargets(uploadTargets)
                shareable.forEach { t ->
                    add(SheetItem("share-network", if (shareable.size == 1) "Share link" else "Share ${t.name} link", sub = "Anyone with the link can view the shot") {
                        shareUploadedLink(context, t)
                    })
                }
                add(pinSheetItem(shot) { vm.setShotPinned(shot.id, it) })
                add(SheetItem(divider = true))
                add(discardItem)
                add(SheetItem("trash", "Delete shot", danger = true) { askDelete() })
            },
            onDismiss = { menu = false },
        )
    }

    if (confirmDelete) {
        coffee.crema.ui.components.DeleteWithVisualizerDialog(
            text = { remote -> coffee.crema.ui.screens.deleteText(shot, remote) },
            what = "shot",
            action = ConfirmAction.DeleteShot,
            remoteAvailable = vm.canDeleteShotOnVisualizer(shot),
            onConfirm = { remote -> vm.deleteShot(shot.id, alsoOnVisualizer = remote); confirmDelete = false; onDeleted() },
            onDismiss = { confirmDelete = false },
        )
    }

}

/** The dashed "PLANNED" entry beside WEIGHT / POUR RATE (issue #10). */
@Composable
private fun PlannedDetailLegend() {
    val color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.5f)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        androidx.compose.foundation.Canvas(Modifier.size(width = 10.dp, height = 3.dp)) {
            drawLine(
                color,
                start = androidx.compose.ui.geometry.Offset(0f, size.height / 2f),
                end = androidx.compose.ui.geometry.Offset(size.width, size.height / 2f),
                strokeWidth = size.height * 0.6f,
                pathEffect = androidx.compose.ui.graphics.PathEffect.dashPathEffect(floatArrayOf(3.dp.toPx(), 2.dp.toPx())),
            )
        }
        Text(
            "PLANNED",
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp, letterSpacing = 0.5.sp, fontWeight = FontWeight.SemiBold),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun DetailMetric(value: String, label: String, color: Color?, modifier: Modifier = Modifier) {
    Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer, modifier = modifier) {
        Column(
            Modifier.padding(vertical = 11.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                value,
                style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 16.sp, fontFeatureSettings = "tnum"),
                color = color ?: MaterialTheme.colorScheme.onSurface,
            )
            Text(
                label,
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun PrivacyPill(label: String, on: Boolean, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(999.dp),
        color = if (on) MaterialTheme.colorScheme.primary.copy(alpha = 0.10f) else Color.Transparent,
        border = androidx.compose.foundation.BorderStroke(
            1.dp,
            if (on) MaterialTheme.colorScheme.primary.copy(alpha = 0.55f) else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.14f),
        ),
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 11.sp),
            color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 5.dp),
            // A pill never wraps its label — narrow-width parity with the
            // tablet PrivacyChip.
            maxLines = 1,
            softWrap = false,
        )
    }
}

private fun shotRatioLabel(shot: ShotMeta): String? =
    // Method-aware (issue #10): espresso speaks yield-out, filter methods
    // water-in — the core's ratio_for_method, shared with the tablet and
    // the web's ratioLabel.
    shot.methodRatioLabel()

/** The ⋮ sheet's pin row (#311): pinned shots keep their capture and skip cleanup. */
private fun pinSheetItem(shot: ShotMeta, onChange: (Boolean) -> Unit) =
    if (shot.pinned) {
        SheetItem("push-pin-fill", "Unpin", sub = "Its capture then counts toward the limit again") { onChange(false) }
    } else {
        SheetItem("push-pin", "Pin", sub = "Keeps its raw capture, and spares it from cleanup") { onChange(true) }
    }
