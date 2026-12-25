package coffee.crema.ui.phone

import coffee.crema.core.ConfirmAction
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.profiles.CremaProfile
import coffee.crema.beans.controlKeys
import coffee.crema.profiles.profileLibraryView
import coffee.crema.profiles.profileSortKeys
import coffee.crema.profiles.resolve
import coffee.crema.profiles.statusKey
import coffee.crema.ui.rememberListSort
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.preferringProfileCount
import coffee.crema.ui.profilesListKey
import coffee.crema.ui.rememberListBool
import coffee.crema.ui.rememberListOptString
import coffee.crema.ui.rememberListString
import coffee.crema.ui.rememberListMemoryState
import coffee.crema.ui.convertTemp
import coffee.crema.ui.convertWeight
import coffee.crema.ui.formatRatio
import coffee.crema.ui.components.*
import coffee.crema.ui.phone.components.*
import coffee.crema.ui.screens.CanvasProfilePreview
import coffee.crema.brew.newRecipeFor
import coffee.crema.core.BrewRecipe
import coffee.crema.ui.brewlog.BrewRecipeCard
import coffee.crema.ui.brewlog.visibleBrewRecipes

/*
 * PhoneProfilesScreen — the handset Profiles library (port of
 * prototype/phone/phone-profiles.jsx), wired to LIVE state.
 *
 * The tablet's 3-column card grid collapses to a single-column list. The
 * pressure curve is each profile's identity, so it leads every card; the
 * loaded profile gets a copper border + "LOADED" badge. Card overflow moves
 * into a modal bottom sheet (CremaOverflowSheet); New becomes an extended FAB.
 */
@Composable
fun PhoneProfilesScreen(
    vm: MainViewModel,
    onNav: (String) -> Unit,
    onConnect: (String) -> Unit,
    /** The nav argument: the section (`recipes`, `profiles`; else All). */
    filter: String? = null,
) {
    val section = coffee.crema.ui.brewlog.LibrarySection.of(filter)
    val recipesOnly = !section.showsProfiles
    val ui by vm.ui.collectAsStateWithLifecycle()
    // Search, both facet axes (#124: status all / pinned / hidden, and roast)
    // and sort live in the hoisted ListMemory (issue #123), shared by both
    // shells: the profile / recipe editors and a host swap keep them.
    var query by rememberListString("profiles/query", "")
    var filter by rememberListString("profiles/filter", "all")
    // One facet at a time (#623): a roast, `b:<beverage>` or `t:<tag>`.
    var facet by rememberListOptString("profiles/facet")
    val (sortState, sortDescState) = rememberListSort("profiles", profileSortKeys)
    var sort by sortState
    var sortDesc by sortDescState
    var menuFor by remember { mutableStateOf<CremaProfile?>(null) }
    var confirmDelete by remember { mutableStateOf<CremaProfile?>(null) }

    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) vm.importProfiles(uri)
    }
    var pendingExport by remember { mutableStateOf<String?>(null) }
    val saveLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/x-ndjson")) { uri ->
        val t = pendingExport; pendingExport = null
        if (uri != null && t != null) vm.writeTextToUri(uri, t)
    }
    // One profile downloads as `<name>.json` (#634), as web's card menu does.
    val saveJsonLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { uri ->
        val t = pendingExport; pendingExport = null
        if (uri != null && t != null) vm.writeTextToUri(uri, t)
    }
    val saveProfile: (String) -> Unit = { id -> vm.profileFile(id)?.let { (name, text) -> pendingExport = text; saveJsonLauncher.launch(name) } }

    // The same library view as the tablet, from the core (#623): Hidden is
    // offered only while something is hidden and falls back to All after.
    // Memoized: only these inputs change it.
    val view = remember(ui.profiles, ui.hiddenProfileIds, ui.profileLastUsed, query, filter, facet, sort, sortDesc, ui.activeProfileId) {
        profileLibraryView(ui.profiles, ui.hiddenProfileIds, ui.profileLastUsed, query, filter, facet, sort, sortDesc, ui.activeProfileId)
    }
    val effectiveFilter = view.statusKey
    val sorted = remember(view, ui.profiles) { view.resolve(ui.profiles) }

    // Brew recipes — the guided-brew library section (issue #10); authored
    // here, run from the Scale screen's Brew tab.
    var showHiddenRecipes by rememberListBool("profiles/showHiddenRecipes", false)
    val hiddenRecipeCount = ui.builtinRecipes.count { it.id in ui.hiddenBuiltinRecipes }
    val recipes = visibleBrewRecipes(
        ui.brewRecipes,
        query,
        builtins = ui.builtinRecipes,
        hidden = ui.hiddenBuiltinRecipes,
        showHidden = showHiddenRecipes && hiddenRecipeCount > 0,
    )
    val builtinRecipeIds = ui.builtinRecipes.map { it.id }.toSet()
    // The effective per-method default (pointer, else the built-in default).
    val defaultRecipeIds = recipes.map { it.method }.distinct()
        .mapNotNull { m -> vm.defaultBrewRecipeFor(m)?.id }.toSet()
    // The editor opens in place over a VM-held draft: a pushed `recipe-edit`
    // route here on the phone (see RecipeEditorScreen).
    var newRecipe by rememberSaveable { mutableStateOf(false) }
    val editRecipe: (BrewRecipe, Boolean) -> Unit = { r, isNew ->
        when {
            // The recipe boot (R11): the step editor over the stored document.
            ui.recipeRun.onRecipes -> vm.editRecipeDoc(coffee.crema.ui.recipes.RecipeDocOwner.PROFILES, r.id)
            else -> vm.openRecipeEdit(coffee.crema.ui.brewlog.RecipeEditOwner.PROFILES, r, isNew)
        }
        onNav(coffee.crema.ui.brewlog.RECIPE_EDIT_ROUTE)
    }
    val recipeImportLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) vm.previewRecipeImport(uri)
    }

    Scaffold(
        topBar = {
            CremaPhoneTopBar(
                title = "Library",
                actions = listOf(
                    BarAction("upload-simple") { importLauncher.launch(arrayOf("application/json", "text/*", "*/*")) },
                    BarAction("download-simple") {
                        vm.allProfilesFile()?.let { pendingExport = it; saveLauncher.launch("crema-profiles.jsonl") }
                    },
                    BarAction("gear-six") { onNav("settings") },
                ),
            )
        },
        floatingActionButton = {
            // Profiles only: New recipe is the Recipes section's own action, and
            // on All the button covers a recipe card's title.
            if (section == coffee.crema.ui.brewlog.LibrarySection.Profiles) {
                CremaNewFab(label = "New profile") { vm.startNewProfile(coffee.crema.core.SaveOrigin.Library); onNav("profile-edit") }
            }
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { inner ->
        Column(Modifier.padding(inner).fillMaxSize()) {
            // Status (All / Pinned / Hidden) and one facet (a roast, beverage
            // or tag) are independent axes (#124), with the core's chips and
            // faceted counts (#623).
            val statusIds = view.statusChips.map { it.id }.toSet()
            // All · Recipes · Profiles (§5.1). The profile filters (status,
            // roast, sort) sit in the Profiles section, under its head, so
            // the recipes aren't topped by filters that don't apply to them.
            coffee.crema.ui.brewlog.LibrarySectionChips(
                section,
                onNav,
                Modifier.padding(start = CremaEdge, end = CremaEdge, bottom = 4.dp),
            )
            // Scroll position per facet + sort (issue #123), kept in ListMemory
            // across the profile / recipe editor routes and a host swap. Rows:
            // search, the profiles (or the empty note), then the recipes after
            // their header + "Your methods".
            // Rows: search, the recipes after their head (and the notice) and
            // "Your methods", then the profiles under theirs (§5.1).
            val shownProfiles = if (recipesOnly) emptyList() else sorted
            val showRecipes = section.showsRecipes && (recipesOnly || effectiveFilter != "hidden")
            val notice = ui.recipeMigrationNotice
            val recipeLead = 1 + 2 + (if (notice != null) 1 else 0)
            val recipeRows = if (showRecipes) recipeLead - 1 + recipes.size + (if (hiddenRecipeCount > 0) 1 else 0) + (if (recipes.isEmpty()) 1 else 0) else 0
            val profileLead = 1 + recipeRows + (if (showRecipes && !recipesOnly) 1 else 0) + (if (!recipesOnly) 1 else 0)
            val listState = rememberListMemoryState(
                profilesListKey(effectiveFilter, facet, sort, sortDesc, showHiddenRecipes) + "|" + section.id,
                shownProfiles.size + recipes.size,
            ) { k ->
                recipes.indexOfFirst { it.id == k }.takeIf { it >= 0 && showRecipes }?.plus(recipeLead)
                    ?: shownProfiles.indexOfFirst { it.id == k }.takeIf { it >= 0 }?.plus(profileLead)
            }
            LazyColumn(
                state = listState,
                modifier = Modifier.weight(1f).fillMaxWidth().testTag("library-list"),
                contentPadding = PaddingValues(start = CremaEdge, end = CremaEdge, top = 8.dp, bottom = 96.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                item {
                    CremaPhoneSearch(
                        query = query,
                        onQueryChange = { query = it },
                        placeholder = when (section) {
                            coffee.crema.ui.brewlog.LibrarySection.Recipes -> "Search recipes"
                            coffee.crema.ui.brewlog.LibrarySection.Profiles -> "Search profiles"
                            else -> "Search the library"
                        },
                    )
                }
                // ── Recipes (hidden while browsing the profile archive).
                if (showRecipes) {
                    item(key = "recipes-head") {
                        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(
                                    "Recipes",
                                    style = MaterialTheme.typography.titleLarge,
                                    modifier = Modifier.weight(1f),
                                )
                                if (ui.recipeRun.onRecipes) {
                                    CremaButton(
                                        onClick = { recipeImportLauncher.launch(arrayOf("application/json", "text/*", "*/*")) },
                                        variant = CremaButtonVariant.Text,
                                        icon = "upload-simple",
                                        label = "Import",
                                        modifier = Modifier.testTag("recipes-import"),
                                    )
                                }
                                CremaButton(
                                    onClick = {
                                        if (ui.recipeRun.onRecipes) newRecipe = true
                                        else editRecipe(newRecipeFor("pourover", System.currentTimeMillis()), true)
                                    },
                                    variant = CremaButtonVariant.Text,
                                    icon = "plus",
                                    label = "New recipe",
                                )
                            }
                        }
                    }
                    if (notice != null) {
                        item(key = "recipes-notice") {
                            coffee.crema.ui.brewlog.RecipeMigrationNotice(
                                notice,
                                onDismiss = vm::dismissRecipeMigrationNotice,
                                recipeBoot = ui.recipeRun.onRecipes,
                            )
                        }
                    }
                    // Your own brewing methods — at the top of the section.
                    item(key = "your-methods") {
                        coffee.crema.ui.brewlog.YourMethodsSection(vm, ui.customMethods, Modifier.padding(top = 4.dp, bottom = 4.dp))
                    }
                    items(recipes, key = { it.id }) { r ->
                        BrewRecipeCard(
                            recipe = r,
                            isDefault = r.id in defaultRecipeIds,
                            onEdit = { editRecipe(r, false) },
                            onDuplicate = {
                                vm.duplicateBrewRecipe(r.id)?.let { editRecipe(it, false) }
                            },
                            onMakeDefault = { vm.setDefaultBrewRecipe(r) },
                            onDelete = { vm.deleteBrewRecipe(r.id) },
                            isBuiltin = r.id in builtinRecipeIds,
                            isHidden = r.id in ui.hiddenBuiltinRecipes,
                            onSetHidden = { h -> vm.setBuiltinRecipeHidden(r.id, h) },
                            onBrew = { vm.pickRecipe(r.id); onNav("brew") },
                            onShare = { vm.shareRecipe(r.id) }.takeIf { ui.recipeRun.onRecipes },
                        )
                    }
                    // Recipes only the step editor can show (R11).
                    if (ui.recipeRun.onRecipes) {
                        items(ui.brewLibrary.docRecipes.filter { query.isBlank() || it.name.contains(query, ignoreCase = true) }, key = { "doc:" + it.id }) { r ->
                            coffee.crema.ui.recipes.DocRecipeCard(
                                r,
                                onBrew = { vm.pickRecipe(r.id); onNav("brew") },
                                onDuplicate = {
                                    vm.duplicateStoredRecipeDoc(coffee.crema.ui.recipes.RecipeDocOwner.PROFILES, r.id)
                                    onNav(coffee.crema.ui.brewlog.RECIPE_EDIT_ROUTE)
                                },
                                onDelete = { vm.deleteBrewRecipe(r.id) },
                                onShare = { vm.shareRecipe(r.id) },
                            ) {
                                vm.editRecipeDoc(coffee.crema.ui.recipes.RecipeDocOwner.PROFILES, r.id)
                                onNav(coffee.crema.ui.brewlog.RECIPE_EDIT_ROUTE)
                            }
                        }
                        items(ui.brewLibrary.unusableRecipes.filter { query.isBlank() || it.name.contains(query, ignoreCase = true) }, key = { "doc:" + it.id }) { r ->
                            coffee.crema.ui.recipes.UnusableRecipeCard(r, onDelete = { vm.deleteBrewRecipe(r.id) })
                        }
                    }
                    if (hiddenRecipeCount > 0) {
                        item(key = "recipes-hidden-toggle") {
                            CremaButton(
                                onClick = { showHiddenRecipes = !showHiddenRecipes },
                                variant = CremaButtonVariant.Text,
                                icon = if (showHiddenRecipes) "caret-down" else "caret-right",
                                label = if (showHiddenRecipes) "Hide hidden recipes" else "Show hidden ($hiddenRecipeCount)",
                                modifier = Modifier.testTag("recipes-show-hidden"),
                            )
                        }
                    }
                    if (recipes.isEmpty()) {
                        item(key = "recipes-empty") {
                            Text(
                                if (query.isBlank()) {
                                    "No recipes yet — start one with New recipe."
                                } else {
                                    "No recipes match your search."
                                },
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.padding(vertical = 10.dp),
                            )
                        }
                    }
                }
                // ── Profiles, under their own head after the recipes.
                if (showRecipes && !recipesOnly) {
                    item(key = "profiles-head") {
                        Text(
                            "Profiles",
                            style = MaterialTheme.typography.titleLarge,
                            modifier = Modifier.padding(top = 14.dp).testTag("library-profiles-head"),
                        )
                    }
                }
                if (!recipesOnly) {
                    item(key = "profile-filters") {
                        CremaFilterChipRow(
                            modifier = Modifier.bleedPastListEdge().testTag("library-profile-filters"),
                            chips = (view.statusChips + view.facetChips).map { chip ->
                                FilterChipSpec(chip.id, chip.label, chip.count.toInt(), icon = if (chip.id == "pinned") "star" else null)
                            },
                            isSelected = { id -> (view.statusChips + view.facetChips).any { it.id == id && it.selected } },
                            onSelect = { id ->
                                if (id in statusIds) filter = if (filter == id && id != "all") "all" else id
                                else facet = if (facet == id) null else id
                            },
                            trailing = {
                                CremaSortControl(
                                    keys = profileSortKeys.controlKeys(),
                                    selectedKey = sort,
                                    descending = sortDesc,
                                    onKeyChange = { sort = it },
                                    onToggleDirection = { sortDesc = !sortDesc },
                                )
                            },
                        )
                    }
                }
                items(shownProfiles, key = { it.id }) { profile ->
                    PhoneProfileCard(
                        profile = profile,
                        isLoaded = profile.id == ui.activeProfileId,
                        weightUnit = ui.weightUnit,
                        tempUnit = ui.tempUnit,
                        onLoad = { vm.loadProfile(profile.id) },
                        onEdit = {
                            if (profile.source == "custom") vm.startEditProfile(profile.id, coffee.crema.core.SaveOrigin.Library) else vm.duplicateProfile(profile.id, coffee.crema.core.SaveOrigin.Library)
                            onNav("profile-edit")
                        },
                        onMenu = { menuFor = profile },
                        onTogglePin = { vm.togglePinProfile(profile.id) },
                    )
                }
                if (!recipesOnly && sorted.isEmpty()) {
                    item {
                        Text(
                            if (query.isBlank()) "No profiles in this view." else "No profiles match your search.",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(vertical = 24.dp),
                        )
                    }
                }
            }
        }
    }


    // Card overflow — modal bottom sheet (the tablet's kebab menu re-homed).
    menuFor?.let { p ->
        val isCustom = p.source == "custom"
        val isHidden = p.id in ui.hiddenProfileIds
        CremaOverflowSheet(
            title = p.name,
            items = buildList {
                add(SheetItem("star", if (p.pinned) "Unpin from favourites" else "Pin to favourites") { vm.togglePinProfile(p.id) })
                add(SheetItem("copy", "Duplicate") { vm.duplicateProfile(p.id, coffee.crema.core.SaveOrigin.Library); onNav("profile-edit") })
                add(SheetItem("download-simple", "Download", sub = "Export as .json profile") { saveProfile(p.id) })
                add(SheetItem(divider = true))
                when {
                    isHidden -> add(SheetItem("arrow-counter-clockwise", "Restore profile") { vm.unarchiveBuiltinProfile(p.id) })
                    isCustom -> add(SheetItem("trash", "Delete profile", danger = true) { confirmDelete = p })
                    else -> add(SheetItem("archive", "Hide from library", sub = "Built-in profile") { vm.archiveBuiltinProfile(p.id) })
                }
            },
            onDismiss = { menuFor = null },
        )
    }

    confirmDelete?.let { p ->
        val text = coffee.crema.ui.deleteProfileText(p.name, ui.beans.preferringProfileCount(p.id))
        CremaConfirmDialog(
            title = text.title,
            body = text.body,
            confirmLabel = text.confirmLabel,
            action = ConfirmAction.DeleteProfile,
            onConfirm = { vm.deleteProfile(p.id); confirmDelete = null },
            onDismiss = { confirmDelete = null },
        )
    }
    if (newRecipe) coffee.crema.ui.recipes.NewRecipeSheet(
        vm, coffee.crema.ui.recipes.RecipeDocOwner.PROFILES, onClose = { newRecipe = false }, onOpened = { onNav(coffee.crema.ui.brewlog.RECIPE_EDIT_ROUTE) },
    )
}

// ── Profile card (proto .pp-card) ────────────────────────────────────────────
@Composable
private fun PhoneProfileCard(
    profile: CremaProfile,
    isLoaded: Boolean,
    weightUnit: String,
    tempUnit: String,
    onLoad: () -> Unit,
    onEdit: () -> Unit,
    onMenu: () -> Unit,
    onTogglePin: () -> Unit,
) {
    val loadedBg =
        if (isLoaded) MaterialTheme.colorScheme.primary.copy(alpha = 0.08f)
            .compositeOverSurface(MaterialTheme.colorScheme.surfaceContainer)
        else MaterialTheme.colorScheme.surfaceContainer
    Surface(
        shape = RoundedCornerShape(CremaCardSpec.phoneRadius),
        color = loadedBg,
        border = if (isLoaded) BorderStroke(1.5.dp, MaterialTheme.colorScheme.primary) else null,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            Modifier.padding(start = 16.dp, end = 16.dp, top = 14.dp, bottom = 12.dp),
            verticalArrangement = Arrangement.spacedBy(11.dp),
        ) {
            // Head: name + sub on the left; LOADED badge + a tappable Favourites
            // star top-right — the star mirrors PhoneBeanCard's direct favourite
            // toggle (was only reachable via the overflow sheet before).
            Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Column(Modifier.weight(1f)) {
                    Text(
                        profile.name,
                        style = MaterialTheme.typography.bodyLarge.copy(fontSize = 17.sp, fontWeight = FontWeight.Medium),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    // Saved before the DE1's 20-step limit: the sub-line says
                    // what to change instead (cohort review 2026-10-28, #6 #6).
                    val stepNote = coffee.crema.profiles.StepCap.note(profile.segments.size)
                    Text(
                        stepNote ?: if (profile.source == "custom") "Custom profile" else "Built-in profile",
                        style = MaterialTheme.typography.bodySmall,
                        color = if (stepNote != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(top = 2.dp),
                    )
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                    if (isLoaded) {
                        Surface(
                            shape = RoundedCornerShape(999.dp),
                            color = MaterialTheme.colorScheme.primary,
                        ) {
                            Row(
                                Modifier.height(24.dp).padding(horizontal = 10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(5.dp),
                            ) {
                                PhIcon("check", sizeDp = 11, tint = MaterialTheme.colorScheme.onPrimary)
                                Text(
                                    "LOADED",
                                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.5.sp, letterSpacing = 0.4.sp, fontWeight = FontWeight.SemiBold),
                                    color = MaterialTheme.colorScheme.onPrimary,
                                )
                            }
                        }
                    }
                    IconButton(onClick = onTogglePin, modifier = Modifier.size(34.dp)) {
                        PhIcon(
                            if (profile.pinned) "star-fill" else "star",
                            sizeDp = 20,
                            tint = if (profile.pinned) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }

            // Curve banner — the profile's identity.
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(64.dp)
                    .clip(MaterialTheme.shapes.medium)
                    .background(MaterialTheme.colorScheme.surfaceContainerLowest),
            ) {
                CanvasProfilePreview(segments = profile.segments, modifier = Modifier.fillMaxSize())
            }

            // Foot: roast pill + 4-up metric strip.
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                profile.roast?.let { RoastPill(it) }
                Spacer(Modifier.weight(1f))
                Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    val cardDose = convertWeight(profile.dose, weightUnit)
                    val cardTemp = convertTemp(profile.brewTemp, tempUnit)
                    CardMetric(formatRatio(profile.dose, profile.yieldOut), "RATIO")
                    CardMetric("${cardDose.value}${cardDose.unit}", "DOSE")
                    CardMetric("${cardTemp.value}${cardTemp.unit}", "TEMP")
                    CardMetric("${profile.preinfuseSeconds}s", "PRE")
                }
            }

            // Actions: Load (pill) + edit + overflow.
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Surface(
                    onClick = onLoad,
                    shape = RoundedCornerShape(999.dp),
                    color = if (isLoaded) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.secondaryContainer,
                    modifier = Modifier.weight(1f).height(40.dp),
                ) {
                    Row(
                        Modifier.fillMaxSize(),
                        horizontalArrangement = Arrangement.Center,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        PhIcon(
                            if (isLoaded) "check-circle" else "arrow-line-down",
                            sizeDp = 16,
                            tint = if (isLoaded) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSecondaryContainer,
                        )
                        Spacer(Modifier.width(7.dp))
                        Text(
                            if (isLoaded) "Loaded on Brew" else "Load on Brew",
                            style = MaterialTheme.typography.labelLarge.copy(fontSize = 13.sp, fontWeight = FontWeight.SemiBold),
                            color = if (isLoaded) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSecondaryContainer,
                        )
                    }
                }
                RoundIconButton("pencil-simple", onEdit)
                RoundIconButton("dots-three-vertical", onMenu)
            }
        }
    }
}

// 40dp round neutral icon button (proto .pm-iconbtn).
@Composable
internal fun RoundIconButton(icon: String, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(999.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHighest,
        modifier = Modifier.size(40.dp),
    ) {
        Box(contentAlignment = Alignment.Center) {
            PhIcon(icon, sizeDp = 18, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

// Roast pill — copper-wash (primary @12%), matching the tablet + web. No per-band
// tints (issue 42): a Light bean reads the same copper as every other roast, and
// the corner radius is fully rounded (999dp) like the tablet pill.
@Composable
internal fun RoastPill(roast: String) {
    Box(
        Modifier
            .clip(RoundedCornerShape(999.dp))
            .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.12f))
            .height(24.dp)
            .padding(horizontal = 10.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            roast.uppercase(),
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.5.sp, letterSpacing = 0.3.sp, fontWeight = FontWeight.SemiBold),
            color = MaterialTheme.colorScheme.primary,
        )
    }
}

// Mono value over a tiny tracked-out label (proto .pp-metric).
@Composable
internal fun CardMetric(value: String, label: String) {
    Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(1.dp)) {
        Text(
            value,
            style = androidx.compose.ui.text.TextStyle(
                fontFamily = coffee.crema.ui.theme.JetBrainsMono,
                fontWeight = FontWeight.Medium,
                fontSize = 14.sp,
                lineHeight = 15.sp,
                fontFeatureSettings = "tnum",
            ),
            color = MaterialTheme.colorScheme.onSurface,
        )
        Text(
            label,
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 8.sp, letterSpacing = 0.5.sp, fontWeight = FontWeight.SemiBold),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
        )
    }
}

// Blend a translucent accent over an opaque surface (CSS color-mix equivalent).
private fun androidx.compose.ui.graphics.Color.compositeOverSurface(
    surface: androidx.compose.ui.graphics.Color,
): androidx.compose.ui.graphics.Color =
    androidx.compose.ui.graphics.Color(
        red = red * alpha + surface.red * (1 - alpha),
        green = green * alpha + surface.green * (1 - alpha),
        blue = blue * alpha + surface.blue * (1 - alpha),
        alpha = 1f,
    )

/** Full width inside the list's [CremaEdge] padding: the chip row scrolls
 * edge to edge and pads itself, as it did above the list. */
private fun Modifier.bleedPastListEdge(): Modifier = layout { measurable, constraints ->
    val extra = (CremaEdge * 2).roundToPx()
    val wide = constraints.maxWidth + extra
    val placeable = measurable.measure(constraints.copy(minWidth = wide, maxWidth = wide))
    layout(constraints.maxWidth, placeable.height) { placeable.place(-extra / 2, 0) }
}
