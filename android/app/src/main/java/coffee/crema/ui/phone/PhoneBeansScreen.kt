package coffee.crema.ui.phone

import coffee.crema.core.ConfirmAction
import coffee.crema.beans.archiveFormat
import coffee.crema.core.ArchiveFormat
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.beans.chipCounts
import coffee.crema.beans.BeanOrder
import coffee.crema.beans.RoasterSelections
import coffee.crema.beans.beanListView
import coffee.crema.beans.beanSortKeys
import coffee.crema.beans.beansInOrder
import coffee.crema.beans.controlKeys
import coffee.crema.beans.resolve
import coffee.crema.beans.roasterListView
import coffee.crema.beans.roasterSortKeys
import coffee.crema.beans.toggleRegion
import coffee.crema.beans.includeArchivedApplies
import coffee.crema.beans.beanDaysOffRoast
import coffee.crema.beans.explanatory
import coffee.crema.beans.forField
import coffee.crema.beans.isFrozen
import coffee.crema.beans.roastBand
import coffee.crema.beans.roastBand5
import coffee.crema.beans.searchBeans
import coffee.crema.beans.searchRoasters
import coffee.crema.core.Bean
import coffee.crema.core.Roaster
import coffee.crema.core.SearchField
import coffee.crema.core.SearchHit
import coffee.crema.ui.BeansViewState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.beansListKey
import coffee.crema.ui.rememberListOptString
import coffee.crema.ui.rememberListSort
import coffee.crema.ui.rememberListMemoryState
import coffee.crema.ui.rememberListString
import coffee.crema.ui.roastersListKey
import coffee.crema.ui.rememberBeansViewState
import coffee.crema.ui.freshnessColor
import coffee.crema.ui.components.*
import coffee.crema.ui.phone.components.*
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import coffee.crema.beans.roasterBagCountLabel
import coffee.crema.ui.components.CremaFilterChip
import androidx.compose.material3.IconButton
import androidx.compose.foundation.layout.size
import androidx.activity.compose.BackHandler
import androidx.compose.ui.draw.alpha

/*
 * PhoneBeansScreen — the handset Beans library (port of
 * prototype/phone/phone-beans.jsx), wired to LIVE state.
 *
 * Bags + Roasters tabs; single column. Bean tiles lead with the roaster-mark
 * avatar, show color-coded freshness and a burn-down bar; the active bean is
 * accented like the loaded profile. Tile overflow lives in a bottom sheet.
 * Roasters are push rows into the pushed `roaster-edit` editor.
 */
@Composable
fun PhoneBeansScreen(
    vm: MainViewModel,
    onNav: (String) -> Unit,
    onConnect: (String) -> Unit,
    beansState: BeansViewState = rememberBeansViewState(),
) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    // Tab / filter / roaster scope live in the hoisted [BeansViewState]: the
    // bag / roaster editors are separate nav destinations, and rotating across
    // the 840dp breakpoint swaps in the tablet host — local state was dropped
    // either way. Roaster scope (#86): tapping a roaster row shows its shelf on
    // the Bags tab, archived bags included. Cleared by its chip or by Back.
    var tab by beansState::tab
    // Search + sort live in the hoisted ListMemory (issue #123), shared with
    // the tablet: the detail / editor round trips and a host swap keep them.
    // The bag facets stay in BeansViewState (#124, with its saved-filter
    // migration), which is hoisted the same way.
    var query by rememberListString("beans/query", "")
    var roasterScopeId by beansState::roasterScopeId
    // Sort keys, labels and defaults come from the core (#622 / #633), the
    // same lists web draws.
    val (sortState, sortDescState) = rememberListSort("beans", beanSortKeys)
    var sort by sortState
    var sortDesc by sortDescState
    val (roasterSortState, roasterSortDescState) = rememberListSort("beans/roasters", roasterSortKeys)
    var roasterSort by roasterSortState
    var roasterSortDesc by roasterSortDescState
    var region by rememberListOptString("beans/roasters/region")
    var menuFor by remember { mutableStateOf<Bean?>(null) }
    var confirmDelete by remember { mutableStateOf<Bean?>(null) }
    var exportSheet by remember { mutableStateOf(false) }
    // Read-only detail (issue 61). Swapped in over this screen rather than
    // pushed as its own route — the same idiom PhoneHistoryScreen uses for the
    // shot detail, so the bottom nav behaves consistently between the two.
    // Hoisted into BeansViewState (#96), shared with the tablet: the detail
    // (and a Log-brew form opened from it — issue #10) survives the host swap.
    var detailId by beansState::detailBeanId

    if (detailId != null) {
        PhoneBeanDetailScreen(
            vm = vm,
            beanId = detailId!!,
            onBack = { detailId = null },
            onEdit = { val id = detailId; detailId = null; if (id != null) { vm.startEditBean(id); onNav("bean-edit") } },
            onOpenShot = { sid ->
                detailId = null
                vm.openShotInHistory(sid)
                onNav("history")
            },
            onSeeAllShots = {
                val id = detailId
                detailId = null
                vm.openBeanShotsInHistory(id)
                onNav("history")
            },
            // The inventory-first door to the Brew Log (issue #10): the bag
            // comes from BeansViewState, the form is the pushed route.
            onLogBrew = { id ->
                vm.openLogBrew(coffee.crema.ui.brewlog.BrewLogOwner.BEANS, beanId = id)
                onNav(coffee.crema.ui.brewlog.LOG_BREW_ROUTE)
            },
        )
        return
    }

    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) vm.importBeanconquerorUri(uri)
    }
    // Beans → Import says its rule first (PLAN 62): a bag you have is replaced when the file's copy is newer.
    var importOpen by remember { mutableStateOf(false) }
    if (importOpen) {
        coffee.crema.ui.components.CremaConfirmDialog(
            title = "Import beans",
            body = coffee.crema.ui.BEANS_IMPORT_BODY,
            confirmLabel = "Choose file",
            icon = "upload-simple",
            onConfirm = { importOpen = false; importLauncher.launch(arrayOf("*/*")) },
            onDismiss = { importOpen = false },
        )
    }
    // Beans → Export: the core's archive plans (#612, #613), saved through the
    // picker. octet-stream keeps the suggested name as given.
    // Saveable: the save picker can outlive this activity, and its answer then
    // lands in a new one that must still know which archive to write (#704).
    var pendingExport by rememberSaveable { mutableStateOf<ArchiveFormat?>(null) }
    val saveLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        val f = pendingExport; pendingExport = null
        if (uri != null && f != null) vm.exportBeansArchive(uri, f)
    }
    val cremaFormat = remember { archiveFormat(ArchiveFormat.CremaLibrary) }
    val bcFormat = remember { archiveFormat(ArchiveFormat.Beanconqueror) }
    val launchSave: (ArchiveFormat) -> Unit = { f ->
        vm.beansArchiveFileName(f)?.let { name -> pendingExport = f; saveLauncher.launch(name) }
    }

    val roasterNameOf: (Bean) -> String? = { b -> ui.roasters.firstOrNull { it.id == b.roasterId }?.name }
    // Core-ranked search (issue 62) — identical matcher, weights and ordering
    // to the tablet and the web PWA.
    val beanHits = searchBeans(ui.beans, ui.roasters, query)
    val roasterHits = searchRoasters(ui.roasters, query)
    // The scope only applies while its roaster exists — a roaster deleted
    // while scoped must not leave an empty, chip-less list behind.
    val scopeRoaster = roasterScopeId?.let { id -> ui.roasters.firstOrNull { it.id == id } }
    val scopeId = scopeRoaster?.id
    // The bag list from the core (#622): the facets (#124: status,
    // include-archived, roast, tags, the shelf scope and the search compose)
    // and their chip counts, the sort, the loaded bag and favourites pinned,
    // relevance first while searching.
    val facets = beansState.facets(scopeId)
    val facetResult = beanListView(ui.beans, facets, BeanOrder(sort, sortDesc, ui.activeBeanId, System.currentTimeMillis()), beanHits)
    val sortedBeans = beansInOrder(ui.beans, facetResult.ids)
    // Back from a roaster's shelf returns to the Roasters directory it came
    // from, rather than leaving the Beans screen.
    BackHandler(enabled = scopeId != null && tab == "bags") { beansState.closeShelf() }
    // The directory from the core (#633): duplicates, region, search, the
    // sort (bag count first, as on the tablet and web) and the live bag counts.
    val roasterSelections = RoasterSelections(roasterSort, roasterSortDesc, region, beansState.showDuplicates)
    val roasterView = roasterListView(ui.roasters, ui.beans, roasterSelections, roasterHits)
    val visibleRoasters = roasterView.resolve(ui.roasters)
    // Merge suggestions (core rule) — the Roasters tab's "X looks like Y" banners.
    val duplicatePairs = remember(ui.roasters) { vm.roasterDuplicates(ui.roasters) }
    val mergeSuggestions = coffee.crema.beans.mergeSuggestions(duplicatePairs, ui.roasters, ui.beans, beansState.dismissedDuplicates)
    val hasTaggedDupes = ui.roasters.any { it.canonicalRoasterId != null }

    Scaffold(
        topBar = {
            CremaPhoneTopBar(
                title = "Beans",
                actions = listOf(
                    BarAction("upload-simple") { importOpen = true },
                    BarAction("download-simple") { exportSheet = true },
                    BarAction("gear-six") { onNav("settings") },
                ),
            )
        },
        floatingActionButton = {
            CremaNewFab(label = "New") {
                if (tab == "bags") { vm.startNewBean(); onNav("bean-edit") }
                else { vm.startEditRoaster(null); onNav("roaster-edit") }
            }
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { inner ->
        Column(Modifier.padding(inner).fillMaxSize()) {
            PhoneTabs(
                options = listOf("bags" to "Bags", "roasters" to "Roasters"),
                value = tab,
                onChange = { tab = it },
            )
            if (tab == "bags") {
                Spacer(Modifier.height(6.dp))
                if (scopeRoaster != null) {
                    // Scope chip: "<roaster> ✕" — tap to return to the full library.
                    Row(Modifier.fillMaxWidth().padding(horizontal = CremaEdge, vertical = 2.dp)) {
                        CremaFilterChip(
                            label = scopeRoaster.name,
                            selected = true,
                            icon = "storefront",
                            trailingIcon = "x",
                            onClick = { roasterScopeId = null },
                        )
                    }
                }
                // Status, roast and tag chips are independent axes (#124):
                // Archived + Light means archived light roasts. Ids carry a
                // group prefix; counts are faceted (what tapping shows).
                val counts = facetResult.chipCounts()
                CremaFilterChipRow(
                    chips = buildList {
                        add(FilterChipSpec("s:all", "All", counts["all"] ?: 0))
                        add(FilterChipSpec("s:active", "Active", counts["active"] ?: 0))
                        add(FilterChipSpec("s:favourite", "Favourite", counts["favourite"] ?: 0, icon = "star"))
                        add(FilterChipSpec("s:frozen", "Frozen", counts["frozen"] ?: 0))
                        add(FilterChipSpec("s:archived", "Archived", counts["archived"] ?: 0))
                        // Archived bags, dimmed, alongside the rest — off by
                        // default; only where it changes the list.
                        if (includeArchivedApplies(facets) && (beansState.includeArchived || facetResult.statusCounts.archived > 0u)) {
                            add(FilterChipSpec("x:include-archived", "Include archived", if (beansState.includeArchived) null else facetResult.archivedHidden.toInt(), icon = "archive"))
                        }
                        add(FilterChipSpec("r:light", "Light", counts["light"] ?: 0))
                        add(FilterChipSpec("r:medium", "Medium", counts["medium"] ?: 0))
                        add(FilterChipSpec("r:dark", "Dark", counts["dark"] ?: 0))
                        facetResult.tagCounts.forEach { t -> add(FilterChipSpec("t:${t.tag}", t.tag, t.count.toInt())) }
                        if (beansState.hasFilters) add(FilterChipSpec("x:clear", "Clear", icon = "x"))
                    },
                    isSelected = { id -> beansState.isChipSelected(id) },
                    onSelect = { id -> beansState.onChip(id) },
                    trailing = {
                        CremaSortControl(
                            keys = beanSortKeys.controlKeys(),
                            selectedKey = sort,
                            descending = sortDesc,
                            onKeyChange = { sort = it },
                            onToggleDirection = { sortDesc = !sortDesc },
                        )
                    },
                )
            } else if (ui.roasters.isNotEmpty()) {
                Spacer(Modifier.height(6.dp))
                // Region chips (from the core's region list), "Show dupes"
                // when any row is a merged duplicate, and the roaster sort.
                CremaFilterChipRow(
                    chips = buildList {
                        if (roasterView.regions.isNotEmpty()) {
                            add(FilterChipSpec("region:", "All"))
                            roasterView.regions.forEach { add(FilterChipSpec("region:$it", it)) }
                        }
                        if (hasTaggedDupes) {
                            add(FilterChipSpec("dupes", if (beansState.showDuplicates) "Hide dupes" else "Show dupes", icon = "link"))
                        }
                    },
                    isSelected = { id ->
                        when {
                            id == "dupes" -> beansState.showDuplicates
                            id == "region:" -> region == null
                            else -> id == "region:$region"
                        }
                    },
                    onSelect = { id ->
                        if (id == "dupes") beansState.showDuplicates = !beansState.showDuplicates
                        else region = toggleRegion(region, id.removePrefix("region:").ifEmpty { null })
                    },
                    trailing = {
                        CremaSortControl(
                            keys = roasterSortKeys.controlKeys(),
                            selectedKey = roasterSort,
                            descending = roasterSortDesc,
                            onKeyChange = { roasterSort = it },
                            onToggleDirection = { roasterSortDesc = !roasterSortDesc },
                        )
                    },
                )
            }
            // The scroll position per tab + filter (issue #123) — kept in
            // ListMemory so the detail swap above, the editors and a host swap
            // return to the same bag. Row 0 is the search field.
            val listState = if (tab == "bags") {
                rememberListMemoryState(beansListKey(facets, sort, sortDesc), sortedBeans.size) { k ->
                    sortedBeans.indexOfFirst { it.id == k }.takeIf { it >= 0 }?.plus(1)
                }
            } else {
                val lead = 1 + mergeSuggestions.size
                rememberListMemoryState(roastersListKey(roasterSelections), visibleRoasters.size) { k ->
                    visibleRoasters.indexOfFirst { it.roaster.id == k }.takeIf { it >= 0 }?.plus(lead)
                }
            }
            LazyColumn(
                state = listState,
                modifier = Modifier.weight(1f).fillMaxWidth(),
                contentPadding = PaddingValues(start = CremaEdge, end = CremaEdge, top = 8.dp, bottom = 96.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                item {
                    CremaPhoneSearch(query = query, onQueryChange = { query = it }, placeholder = "Search beans, origin, notes…")
                }
                if (tab == "bags") {
                    // Flat list ordered by the shared sort (loaded → favourites →
                    // rest). The filter chips are the only grouping now — no
                    // Active/Frozen/Archived status sections; a bean's state still
                    // reads from its card pills.
                    items(sortedBeans, key = { it.id }) { bean ->
                        PhoneBeanTile(
                            bean = bean,
                            roasterName = roasterNameOf(bean),
                            hit = beanHits.hit(bean.id),
                            isActive = bean.id == ui.activeBeanId,
                            onOpen = { detailId = bean.id },
                            onPrimary = {
                                if (bean.archivedAt != null) vm.unarchiveBean(bean.id)
                                else vm.setActiveBean(bean.id)
                            },
                            onEdit = { vm.startEditBean(bean.id); onNav("bean-edit") },
                            onMenu = { menuFor = bean },
                            onToggleFavourite = { vm.toggleBeanFavourite(bean.id) },
                        )
                    }
                    if (sortedBeans.isEmpty()) {
                        item {
                            CremaEmptyState(
                                if (ui.beans.isEmpty()) "No beans yet — add a bag to get started." else "No beans match your search or filters.",
                                modifier = Modifier.fillMaxWidth().padding(vertical = 24.dp),
                            )
                        }
                    }
                } else {
                    items(mergeSuggestions, key = { "merge:" + it.dupe.id }) { s ->
                        coffee.crema.ui.components.RoasterMergeBanner(
                            suggestion = s,
                            onKeepSeparate = { beansState.dismissedDuplicates = beansState.dismissedDuplicates + s.dupe.id },
                            onMerge = { vm.mergeRoaster(s.canonical.id, s.dupe.id) },
                        )
                    }
                    items(visibleRoasters, key = { it.roaster.id }) { row ->
                        val roaster = row.roaster
                        PhoneRoasterRow(
                            roaster = roaster,
                            bagCountLabel = roasterBagCountLabel(row),
                            duplicateOf = roaster.canonicalRoasterId?.let { id -> ui.roasters.firstOrNull { it.id == id }?.name ?: "a removed roaster" },
                            onUnmerge = { vm.unmergeRoaster(roaster.id) },
                            onClick = { beansState.openShelf(roaster.id) },
                            onEdit = { vm.startEditRoaster(roaster.id); onNav("roaster-edit") },
                        )
                    }
                    if (visibleRoasters.isEmpty()) {
                        item {
                            CremaEmptyState(
                                if (ui.roasters.isEmpty()) "No roasters yet — add one to group your bags." else "No roasters match your search.",
                                modifier = Modifier.fillMaxWidth().padding(vertical = 24.dp),
                            )
                        }
                    }
                }
            }
        }
    }

    // Export-format sheet (the tablet's split button, phone-native).
    if (exportSheet) {
        CremaOverflowSheet(
            title = "Export as",
            items = listOf(
                // The labels say what is inside each file; the core names them (#612, #613).
                SheetItem("file-zip", cremaFormat.label, sub = cremaFormat.detail) { launchSave(ArchiveFormat.CremaLibrary) },
                SheetItem("file-zip", bcFormat.label, sub = bcFormat.detail) { launchSave(ArchiveFormat.Beanconqueror) },
            ),
            onDismiss = { exportSheet = false },
        )
    }

    // Tile overflow — modal bottom sheet.
    menuFor?.let { b ->
        CremaOverflowSheet(
            title = listOfNotNull(roasterNameOf(b), b.name).joinToString(" · "),
            items = buildList {
                add(SheetItem("star", if (b.favourite == true) "Unfavourite" else "Favourite") { vm.toggleBeanFavourite(b.id) })
                add(SheetItem("copy", "Duplicate bag") { vm.duplicateBean(b.id) })
                add(SheetItem("snowflake", if (b.isFrozen) "Take out of freezer" else "Move to freezer") {
                    if (b.isFrozen) vm.defrostBean(b.id) else vm.freezeBean(b.id)
                })
                add(SheetItem("archive", if (b.archivedAt != null) "Restore to active" else "Archive") {
                    if (b.archivedAt != null) vm.unarchiveBean(b.id) else vm.archiveBean(b.id)
                })
                add(SheetItem(divider = true))
                add(SheetItem("trash", "Delete bag", danger = true) { confirmDelete = b })
            },
            onDismiss = { menuFor = null },
        )
    }

    confirmDelete?.let { b ->
        coffee.crema.ui.components.DeleteWithVisualizerDialog(
            title = "Delete bag?",
            body = "“${b.name}” will be removed from your library. This can’t be undone.",
            what = "bag",
            action = ConfirmAction.DeleteBag,
            remoteAvailable = vm.canDeleteOnVisualizer(b.visualizerId),
            onConfirm = { remote -> vm.deleteBean(b.id, remote); confirmDelete = null },
            onDismiss = { confirmDelete = null },
        )
    }
}

// ── Bags / Roasters tabs (proto .pb-tab — text + 3dp primary underline) ──────
@Composable
internal fun PhoneTabs(options: List<Pair<String, String>>, value: String, onChange: (String) -> Unit) {
    Row(Modifier.fillMaxWidth().padding(horizontal = CremaEdge)) {
        options.forEach { (id, label) ->
            val on = value == id
            Column(
                Modifier
                    .weight(1f)
                    .clip(MaterialTheme.shapes.small)
                    .clickable { onChange(id) },
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Box(Modifier.height(40.dp), contentAlignment = Alignment.Center) {
                    Text(
                        label,
                        style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
                        color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Box(
                    Modifier
                        .fillMaxWidth(0.6f)
                        .height(3.dp)
                        .clip(RoundedCornerShape(topStart = 3.dp, topEnd = 3.dp))
                        .background(if (on) MaterialTheme.colorScheme.primary else Color.Transparent),
                )
            }
        }
    }
}

// ── Bean tile (proto .pb-tile) ───────────────────────────────────────────────
@Composable
private fun PhoneBeanTile(
    bean: Bean,
    roasterName: String?,
    hit: SearchHit?,
    isActive: Boolean,
    /** Tap the tile BODY → the read-only detail (issue 61). The action row
     *  keeps its own taps: users who know what they want should not be routed
     *  through a detail screen to get there. */
    onOpen: () -> Unit,
    onPrimary: () -> Unit,
    onEdit: () -> Unit,
    onMenu: () -> Unit,
    onToggleFavourite: () -> Unit,
) {
    val tel = CremaTheme.telemetry
    val band = roastBand5(bean.roastLevel?.toInt())
    val days = beanDaysOffRoast(bean)
    val frozen = bean.isFrozen
    val archived = bean.archivedAt != null
    val tileBg =
        if (isActive) MaterialTheme.colorScheme.primary.copy(alpha = 0.08f)
            .blendOver(MaterialTheme.colorScheme.surfaceContainer)
        else MaterialTheme.colorScheme.surfaceContainer

    Surface(
        shape = RoundedCornerShape(CremaCardSpec.phoneRadius),
        color = tileBg,
        border = if (isActive) BorderStroke(1.5.dp, MaterialTheme.colorScheme.primary) else null,
        // Archived bags are dimmed (web parity) — a roaster's shelf mixes them
        // in with the live ones (#86).
        modifier = Modifier.fillMaxWidth().alpha(if (archived) 0.6f else 1f),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(11.dp)) {
          Column(
              Modifier.fillMaxWidth().clickable(onClick = onOpen),
              verticalArrangement = Arrangement.spacedBy(11.dp),
          ) {
            // Head: avatar + roaster/name/origin + Active badge or rating stars.
            Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                BeanAvatar(
                    beanId = bean.id, imageRef = bean.imageRef, updatedAt = bean.updatedAt,
                    fallbackName = roasterName ?: bean.name, sizeDp = 46, cornerDp = 12, fontSize = 17.sp,
                )
                Column(Modifier.weight(1f)) {
                    if (roasterName != null) Text(
                        highlighted(hit.forField(SearchField.Roaster)?.snippet, roasterName),
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        highlighted(hit.forField(SearchField.Name)?.snippet, bean.name),
                        style = MaterialTheme.typography.bodyLarge.copy(fontWeight = FontWeight.Medium),
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    val origin = listOfNotNull(
                        bean.origin?.country?.takeIf { it.isNotBlank() },
                        bean.origin?.region?.takeIf { it.isNotBlank() },
                        bean.origin?.processing?.takeIf { it.isNotBlank() },
                    ).joinToString(" · ")
                    if (origin.isNotEmpty()) Text(
                        origin,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(top = 1.dp),
                    )
                    // Why this bag is in the results — only when the query landed
                    // somewhere the tile does not already show.
                    hit.explanatory()?.let { why -> SearchWhy(why) }
                }
                // Top-right reserved for the favourite star (the clear, direct way to
                // favourite — mirrors the tablet) + the ACTIVE badge when loaded. The
                // rating moved down to sit with the other bean stats.
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                    if (isActive) {
                        Surface(shape = RoundedCornerShape(999.dp), color = MaterialTheme.colorScheme.primary) {
                            Row(
                                Modifier.height(24.dp).padding(horizontal = 10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(5.dp),
                            ) {
                                PhIcon("check", sizeDp = 11, tint = MaterialTheme.colorScheme.onPrimary)
                                Text(
                                    "ACTIVE",
                                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp, letterSpacing = 0.4.sp, fontWeight = FontWeight.SemiBold),
                                    color = MaterialTheme.colorScheme.onPrimary,
                                )
                            }
                        }
                    }
                    IconButton(onClick = onToggleFavourite, modifier = Modifier.size(34.dp)) {
                        PhIcon(
                            if (bean.favourite == true) "star-fill" else "star",
                            sizeDp = 20,
                            tint = if (bean.favourite == true) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }

            // Pills + freshness line.
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                band?.let { RoastPill(it) }
                if (frozen) FrozenPill()
                if (bean.decaf == true) NeutralPill("DECAF")
                // Rating now sits with the other bean stats (was the 5-star block top-right).
                if ((bean.rating?.toInt() ?: 0) > 0) CremaStarRating(
                    bean.rating?.toInt() ?: 0,
                    starDp = 13,
                    emptyTint = MaterialTheme.colorScheme.outline,
                )
                Spacer(Modifier.weight(1f))
                val freshColor = freshnessColor(frozen, bean.roastLevel?.toInt(), days)
                val freshLabel = when {
                    frozen -> "frozen"
                    days == null -> "no roast date"
                    else -> "${days}d off roast"
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                    Box(Modifier.size(6.dp).clip(CircleShape).background(freshColor))
                    Text(
                        freshLabel,
                        style = TextStyle(fontFamily = JetBrainsMono, fontSize = 11.sp, fontWeight = FontWeight.Medium),
                        color = freshColor,
                    )
                }
            }

            // Burn-down (only when the bag size is known).
            if ((bean.bagSize ?: 0f) > 0f) {
                val pct = ((bean.remaining ?: 0f) / (bean.bagSize ?: 0f)).coerceIn(0f, 1f)
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.Bottom) {
                        Text(
                            "REMAINING",
                            style = MaterialTheme.typography.labelSmall.copy(fontSize = 11.sp, letterSpacing = 0.3.sp),
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Text(
                            "${(bean.remaining ?: 0f).toInt()} / ${(bean.bagSize ?: 0f).toInt()} g",
                            style = TextStyle(fontFamily = JetBrainsMono, fontSize = 12.sp, fontWeight = FontWeight.Medium, fontFeatureSettings = "tnum"),
                            color = MaterialTheme.colorScheme.onSurface,
                        )
                    }
                    val barColor = when {
                        (bean.remaining ?: 0f) <= 0f -> MaterialTheme.colorScheme.outline
                        frozen -> tel.flow
                        else -> MaterialTheme.colorScheme.primary
                    }
                    Box(
                        Modifier.fillMaxWidth().height(7.dp).clip(RoundedCornerShape(999.dp))
                            .background(MaterialTheme.colorScheme.surfaceContainerHighest),
                    ) {
                        if (pct > 0f) Box(
                            Modifier.fillMaxWidth(pct).fillMaxHeight()
                                .clip(RoundedCornerShape(999.dp)).background(barColor),
                        )
                    }
                }
            }
          }

            // Actions: Set active / Active bean / Restore + edit + overflow.
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Surface(
                    onClick = onPrimary,
                    shape = RoundedCornerShape(999.dp),
                    color = if (isActive) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.secondaryContainer,
                    modifier = Modifier.weight(1f).height(38.dp),
                ) {
                    Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
                        PhIcon(
                            if (isActive) "check-circle" else "coffee-bean",
                            sizeDp = 15,
                            tint = if (isActive) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSecondaryContainer,
                        )
                        Spacer(Modifier.width(7.dp))
                        Text(
                            when {
                                isActive -> "Active bean"
                                archived -> "Restore"
                                else -> "Set active"
                            },
                            style = MaterialTheme.typography.labelLarge.copy(fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold),
                            color = if (isActive) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSecondaryContainer,
                        )
                    }
                }
                RoundIconButton("pencil-simple", onEdit)
                RoundIconButton("dots-three-vertical", onMenu)
            }
        }
    }
}

@Composable
private fun FrozenPill() {
    val bg = Color(0xFF4A6FA5).copy(alpha = 0.26f)
    Row(
        Modifier.clip(RoundedCornerShape(7.dp)).background(bg).height(23.dp).padding(horizontal = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        PhIcon("snowflake", sizeDp = 11, tint = Color(0xFF8FB0DD))
        Text(
            "FROZEN",
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp, letterSpacing = 0.3.sp, fontWeight = FontWeight.SemiBold),
            color = Color(0xFF8FB0DD),
        )
    }
}

@Composable
private fun NeutralPill(text: String) {
    Box(
        Modifier.clip(RoundedCornerShape(7.dp)).background(MaterialTheme.colorScheme.surfaceContainerHighest)
            .height(23.dp).padding(horizontal = 9.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text,
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp, letterSpacing = 0.3.sp, fontWeight = FontWeight.SemiBold),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

// ── Roaster push row (proto .pb-roaster) ─────────────────────────────────────
// Tap → the roaster's shelf on the Bags tab, archived bags included (#86);
// the trailing pencil edits.
@Composable
private fun PhoneRoasterRow(
    roaster: Roaster,
    bagCountLabel: String,
    duplicateOf: String?,
    onUnmerge: () -> Unit,
    onClick: () -> Unit,
    onEdit: () -> Unit,
) {
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(
            Modifier.padding(horizontal = 14.dp, vertical = 13.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(13.dp),
        ) {
            RoasterMarkAvatar(name = roaster.name, sizeDp = 42, cornerDp = 12, fontSize = 16.sp)
            Column(Modifier.weight(1f)) {
                Text(
                    roaster.name,
                    style = MaterialTheme.typography.bodyLarge.copy(fontWeight = FontWeight.Medium),
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                val loc = listOfNotNull(
                    roaster.city?.takeIf { it.isNotBlank() },
                    roaster.country?.takeIf { it.isNotBlank() },
                ).joinToString(", ")
                Text(
                    listOf(loc, bagCountLabel).filter { it.isNotEmpty() }.joinToString(" · "),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                duplicateOf?.let { name ->
                    coffee.crema.ui.components.DuplicateOfLabel(name, onUnmerge, Modifier.padding(top = 4.dp))
                }
            }
            IconButton(onClick = onEdit, modifier = Modifier.size(32.dp)) {
                PhIcon(
                    "pencil-simple", sizeDp = 18, tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    contentDescription = "Edit ${roaster.name}",
                )
            }
            PhIcon("caret-right", sizeDp = 18, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

// CSS color-mix equivalent: composite a translucent tint over an opaque base.
private fun Color.blendOver(base: Color): Color = Color(
    red = red * alpha + base.red * (1 - alpha),
    green = green * alpha + base.green * (1 - alpha),
    blue = blue * alpha + base.blue * (1 - alpha),
    alpha = 1f,
)
