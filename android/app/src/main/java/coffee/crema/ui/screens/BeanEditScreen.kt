package coffee.crema.ui.screens

import coffee.crema.ui.fmt
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.InputChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.ui.Alignment
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import coffee.crema.beans.BAG_PRESETS
import coffee.crema.beans.BagEditDraft
import coffee.crema.beans.BeanDraft
import coffee.crema.beans.CatalogueClashGate
import coffee.crema.beans.CatalogueFields
import coffee.crema.beans.CataloguePickInput
import coffee.crema.beans.catalogueFillStatus
import coffee.crema.beans.offerBagPick
import coffee.crema.beans.stillNamedBy
import coffee.crema.beans.subline
import coffee.crema.core.CatalogueCoffeeBag
import coffee.crema.core.CataloguePickRoaster
import coffee.crema.ui.components.CatalogueClashDialog
import coffee.crema.ui.remoteBagGrindsNote
import kotlinx.coroutines.launch
import androidx.compose.runtime.rememberCoroutineScope
import coffee.crema.beans.applyBeanEdits
import coffee.crema.beans.costText
import coffee.crema.beans.isFrozen
import coffee.crema.core.Bean
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.BeanPhotoBox
import coffee.crema.ui.components.RoastPicker
import coffee.crema.ui.components.rememberBeanPhotoPicker
import coffee.crema.ui.components.roasterMark
import coffee.crema.ui.components.roasterTone
import coffee.crema.ui.components.CatalogueSearchField
import coffee.crema.ui.components.CremaAnchoredPopup
import coffee.crema.ui.components.CremaStarRating
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaMenuItem
import coffee.crema.ui.components.CremaMenuSurface
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaIconButton
import coffee.crema.ui.components.CremaSegmentedButton
import coffee.crema.ui.components.CremaStepper
import coffee.crema.ui.components.CremaSwitch
import coffee.crema.ui.components.CremaDateField
import coffee.crema.ui.components.CremaTextField
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.SegOption
import coffee.crema.ui.components.commitPendingTag
import coffee.crema.ui.components.rememberConfirmLeave
import coffee.crema.ui.components.rememberDirty
import coffee.crema.ui.theme.JetBrainsMono

/*
 * Bean editor (the pushed `bean-edit` route) — a full port of tablet/
 * bean-edit-screen.jsx: a two-pane shell (left rail = photo + numbered TOC +
 * help; right = 8 numbered form blocks: Identity, Roast & mix, Dates, Bag &
 * Grind, Origin, Tasting, Buy again, Notes). Save maps the whole editor state
 * onto the core `Bean` via `vm.updateBean(id, roaster) { it.copy(...) }` — every
 * field already exists on the core type, so this is pure shell wiring (no FFI).
 */
private val BE_TOC = listOf("Identity", "Roast & mix", "Dates", "Bag & Grind", "Origin", "Tasting", "Buy again", "Notes")
private val MIX_OPTIONS = listOf(SegOption("single", "Single"), SegOption("blend", "Blend"))
private val ROASTTYPE_OPTIONS = listOf(
    SegOption("", "None"),
    SegOption("espresso", "Espresso"),
    SegOption("filter", "Filter"),
    SegOption("omni", "Omni"),
)

/** What the bag editor says with no bag to show: [gone] names one deleted elsewhere while it was open. */
fun beanEditorEmptyText(gone: String?): String =
    gone?.let { "“$it” was deleted elsewhere (a sync or another device), so your changes weren’t saved." } ?: "No bean selected."

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun BeanEditScreen(vm: MainViewModel, onBack: () -> Unit) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val bean = ui.beans.firstOrNull { it.id == ui.editingBeanId }
        ?: ui.draftBean?.takeIf { it.id == ui.editingBeanId }

    if (bean == null) {
        Column(Modifier.fillMaxSize().padding(14.dp)) {
            CremaIconButton(icon = "arrow-left", onClick = onBack)
            // Deleted elsewhere while open (a sync, another device): say so (PLAN follow-up 10).
            Text(beanEditorEmptyText(ui.editingBeanGone), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        return
    }

    val isNew = ui.beans.none { it.id == bean.id }
    val roasterName0 = bean.roasterId?.let { rid -> ui.roasters.firstOrNull { it.id == rid }?.name } ?: ""
    // What the form below opened on: Save lands only what changed from it.
    val asOpened = remember(bean.id) { bean }
    var name by remember(bean.id) { mutableStateOf(bean.name) }
    var roaster by remember(bean.id) { mutableStateOf(roasterName0) }
    val tags = remember(bean.id) { mutableStateListOf<String>().apply { addAll(bean.tags.orEmpty()) } }
    val tagPending = remember(bean.id) { mutableStateOf("") }
    var active by remember(bean.id) { mutableStateOf(bean.id == ui.activeBeanId) }
    var pinned by remember(bean.id) { mutableStateOf(bean.favourite == true) }
    var decaf by remember(bean.id) { mutableStateOf(bean.decaf == true) }
    var roast by remember(bean.id) { mutableStateOf(bean.roastLevel?.toInt() ?: 6) }
    var mixSel by remember(bean.id) { mutableStateOf(bean.mix?.string ?: "single") }
    var roastTypeSel by remember(bean.id) { mutableStateOf(bean.roastType?.string ?: "") }
    var roasted by remember(bean.id) { mutableStateOf(bean.roastedOn ?: "") }
    var opened by remember(bean.id) { mutableStateOf(bean.openedOn ?: "") }
    var frozen by remember(bean.id) { mutableStateOf(bean.isFrozen) }
    var archived by remember(bean.id) { mutableStateOf(bean.archivedAt != null) }
    var bagSize by remember(bean.id) { mutableStateOf((bean.bagSize ?: 0f).toDouble()) }
    var remaining by remember(bean.id) { mutableStateOf((bean.remaining ?: 0f).toDouble()) }
    // Remaining follows the core rule (REVIEW-CORE H6) until the user sets it.
    var remainingTouched by remember(bean.id) { mutableStateOf(false) }
    val shownRemaining = remember(bean.id, bagSize, remaining, remainingTouched) {
        if (remainingTouched) remaining
        else coffee.crema.beans.editedRemaining(asOpened, bagSize, remaining, remainingTouched = false).toDouble()
    }
    // "Grind per grinder" (#488): the bag's rows as the editor's draft.
    val grinds = remember(bean.id) { mutableStateListOf<coffee.crema.core.BagGrind>().apply { addAll(bean.grinds.orEmpty()) } }
    // Grinders the "Add a grinder" box picked: stored on Save, dropped on Cancel (FINAL S7).
    val stagedGrinders = remember(bean.id) { mutableStateListOf<coffee.crema.core.Grinder>() }
    var grindsToFix by remember(bean.id) { mutableStateOf(emptySet<String>()) }
    val lastGrinds = remember(bean.id, ui.history.version) { vm.lastGrindsForBag(bean.id) }
    var linkedProfileId by remember(bean.id) { mutableStateOf(bean.linkedProfileId) }
    var country by remember(bean.id) { mutableStateOf(bean.origin?.country ?: "") }
    var region by remember(bean.id) { mutableStateOf(bean.origin?.region ?: "") }
    var farm by remember(bean.id) { mutableStateOf(bean.origin?.farm ?: "") }
    var farmer by remember(bean.id) { mutableStateOf(bean.origin?.farmer ?: "") }
    var variety by remember(bean.id) { mutableStateOf(bean.origin?.variety ?: "") }
    var elevation by remember(bean.id) { mutableStateOf(bean.origin?.elevation ?: "") }
    var processing by remember(bean.id) { mutableStateOf(bean.origin?.processing ?: "") }
    var harvestTime by remember(bean.id) { mutableStateOf(bean.origin?.harvestTime ?: "") }
    var rating by remember(bean.id) { mutableStateOf(bean.rating?.toInt() ?: 0) }
    var qualityScore by remember(bean.id) { mutableStateOf(bean.qualityScore ?: "") }
    var tastingNotes by remember(bean.id) { mutableStateOf(bean.tastingNotes ?: "") }
    var placeOfPurchase by remember(bean.id) { mutableStateOf(bean.placeOfPurchase ?: "") }
    var cost by remember(bean.id) { mutableStateOf(costText(bean.cost)) }
    var url by remember(bean.id) { mutableStateOf(bean.url ?: "") }
    var notes by remember(bean.id) { mutableStateOf(bean.notes ?: "") }

    // Visualizer catalogue search (signed-in only; the catalogue GETs are open
    // to free accounts). A pick looks up the bag's catalogue roaster (website /
    // country), then runs the core clash check: no clash → empty fields fill at
    // once; a clash → "Keep mine" / "Use catalogue" (dismiss = nothing). The
    // core also resolves the roaster — an existing row linked to / named like
    // the catalogue roaster, or a seed — which is written at Save.
    val vizState by vm.visualizer.state.collectAsStateWithLifecycle()
    var roastSet by remember(bean.id) { mutableStateOf(bean.roastLevel != null) }
    var canonicalCoffeeBagId by remember(bean.id) { mutableStateOf(bean.canonicalCoffeeBagId) }
    var canonicalRoasterId by remember(bean.id) { mutableStateOf(bean.canonicalRoasterId) }
    var catalogueLabel by remember(bean.id) { mutableStateOf<String?>(null) }
    var catalogueStatus by remember(bean.id) { mutableStateOf<String?>(null) }
    var pickedRoaster by remember(bean.id) { mutableStateOf<CataloguePickRoaster?>(null) }
    val clashGate = remember { CatalogueClashGate() }
    val pickScope = rememberCoroutineScope()
    val catalogueFields = {
        CatalogueFields(
            name = name, roaster = roaster, roast = roast.takeIf { roastSet },
            country = country, region = region, farmer = farmer, variety = variety,
            elevation = elevation, processing = processing, harvestTime = harvestTime,
            tastingNotes = tastingNotes, url = url,
            canonicalCoffeeBagId = canonicalCoffeeBagId, canonicalRoasterId = canonicalRoasterId,
        )
    }
    val applyCatalogue: (CatalogueCoffeeBag) -> Unit = { entry ->
        pickScope.launch {
            val prevStatus = catalogueStatus
            if (entry.canonicalRoasterId.isNotBlank()) catalogueStatus = "Looking up the roaster…"
            val fetched = vm.visualizer.lookupCatalogueRoaster(entry.canonicalRoasterId, entry.roasterName)
            catalogueStatus = prevStatus
            offerBagPick(
                gate = clashGate,
                input = { CataloguePickInput(catalogueFields(), bean, entry, ui.roasters, fetched) },
                onApplied = { pick ->
                    val f = pick.fields
                    name = f.name; roaster = f.roaster
                    f.roast?.let { roast = it; roastSet = true }
                    country = f.country; region = f.region; farmer = f.farmer; variety = f.variety
                    elevation = f.elevation; processing = f.processing; harvestTime = f.harvestTime
                    tastingNotes = f.tastingNotes; url = f.url
                    canonicalCoffeeBagId = f.canonicalCoffeeBagId; canonicalRoasterId = f.canonicalRoasterId
                    pick.roaster?.let { pickedRoaster = it }
                    catalogueLabel = listOf(entry.name, entry.roasterName).filter { it.isNotBlank() }.joinToString(" · ")
                    catalogueStatus = catalogueFillStatus(pick.filledCount)
                },
                onError = { catalogueStatus = "Couldn't apply the catalogue entry." },
            )
        }
    }
    val unlinkCatalogue: () -> Unit = {
        canonicalCoffeeBagId = null; canonicalRoasterId = null
        catalogueLabel = null; catalogueStatus = null
    }

    // Opened can't precede roasted (ISO yyyy-MM-dd sorts chronologically). Gates Save.
    val datesValid = roasted.isBlank() || opened.isBlank() || opened >= roasted

    // The form as one value: what Save writes, and what the unsaved-changes
    // guard compares with the form as opened (#609).
    val beanDraft = {
        BeanDraft(
            name = name, roast = roast, mixSel = mixSel, roastTypeSel = roastTypeSel,
            roasted = roasted, opened = opened, frozen = frozen, archived = archived,
            decaf = decaf, pinned = pinned, bagSize = bagSize, remaining = remaining, remainingTouched = remainingTouched,
            country = country, region = region, farm = farm, farmer = farmer, variety = variety,
            elevation = elevation, processing = processing, harvestTime = harvestTime,
            grinds = if (bean.grinds == null && grinds.isEmpty()) null else grinds.toList(),
            linkedProfileId = linkedProfileId, rating = rating, qualityScore = qualityScore,
            tastingNotes = tastingNotes, placeOfPurchase = placeOfPurchase, cost = cost,
            url = url, notes = notes, tags = tags.toList(),
            canonicalCoffeeBagId = canonicalCoffeeBagId, canonicalRoasterId = canonicalRoasterId,
        )
    }
    val dirty = rememberDirty(
        bean.id,
        BagEditDraft(beanDraft(), roaster, pickedRoaster, active, stagedGrinders.toList(), tagPending.value.trim()),
    )
    // Back, the back arrow and Cancel ask first when there are edits (#609).
    val confirmLeave = rememberConfirmLeave(dirty = dirty, onLeave = onBack)

    val focusManager = androidx.compose.ui.platform.LocalFocusManager.current
    val save: () -> Unit = save@{
        // A field still being typed (a grind's rpm, no Done yet) commits on
        // losing focus: let it go first, so the draft read below has it, as
        // web's blur does (#1099 review).
        focusManager.clearFocus(force = true)
        // A row with no grind can't be saved: "Enter a grind or remove this row".
        grindsToFix = coffee.crema.beans.bagGrindsToFix(bean.copy(grinds = beanDraft().grinds)).toSet()
        if (grindsToFix.isNotEmpty()) return@save
        commitPendingTag(tags, tagPending)
        val draft = beanDraft()
        vm.updateBean(bean.id, roaster, pickedRoaster?.takeIf { it.stillNamedBy(roaster) }, asOpened) { b ->
            applyBeanEdits(b, draft)
        }
        // Before the bag pick below: its starred grinder may be one staged here.
        vm.saveStagedGrinders(bean.id, stagedGrinders.toList())
        if (active) {
            vm.setActiveBean(bean.id)
        } else if (ui.activeBeanId == bean.id) {
            // The flag was switched OFF for the currently-active bag — clear it
            // (previously a silent one-way no-op).
            vm.setActiveBean(null)
        }
        onBack()
    }

    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
        // ── Top bar ──────────────────────────────────────────────────────────
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            CremaIconButton(icon = "arrow-left", onClick = confirmLeave)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Eyebrow(if (isNew) "Beans › New bean" else "Beans › Edit bean")
                Text(
                    listOfNotNull(roaster.ifBlank { null }, name.ifBlank { "Untitled bag" }).joinToString(" · "),
                    style = MaterialTheme.typography.titleLarge,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                )
            }
            CremaButton(onClick = confirmLeave, variant = CremaButtonVariant.Text, label = "Cancel")
            CremaButton(onClick = save, icon = "check", label = "Save", enabled = datesValid)
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)

        // ── Two-pane body ────────────────────────────────────────────────────
        Row(Modifier.weight(1f).fillMaxWidth()) {
            // Left rail — photo + TOC + help.
            Column(
                Modifier.width(280.dp).fillMaxHeight().verticalScroll(rememberScrollState()).padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp),
            ) {
                BeanPhotoEditor(vm, bean, roaster)
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    BE_TOC.forEachIndexed { i, label ->
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Text(
                                fmt("%02d", i + 1),
                                style = MaterialTheme.typography.labelMedium.copy(fontFamily = JetBrainsMono),
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Text(label, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface)
                        }
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    PhIcon("info", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(
                        "Required fields are marked *. Everything else is optional and editable later.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            Box(Modifier.width(1.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outlineVariant))

            // Right column — the form blocks.
            Column(
                Modifier.weight(1f).fillMaxHeight().verticalScroll(rememberScrollState()).padding(horizontal = 32.dp).padding(top = 20.dp, bottom = 40.dp),
                verticalArrangement = Arrangement.spacedBy(24.dp),
            ) {
                BeBlock("01", "Identity", "The name and roaster this bag is filed under.") {
                    if (vizState.signedIn) {
                        BeRow("Visualizer catalogue", "Find this bag to fill in the details. You're asked before anything you typed is replaced.", stack = true) {
                            CatalogueSearchField(
                                search = { q -> vm.visualizer.searchCatalogue(q).entries },
                                onPick = applyCatalogue,
                                title = { it.name },
                                subline = { it.subline() },
                                linkedLabel = catalogueLabel ?: canonicalCoffeeBagId?.let { "Visualizer catalogue" },
                                onUnlink = unlinkCatalogue,
                                status = catalogueStatus,
                            )
                            CatalogueClashDialog(clashGate)
                        }
                    }
                    BeField("Name *", name) { name = it }
                    BeField("Roaster *", roaster) { roaster = it }
                    Eyebrow("Tags")
                    TagChips(tags, tagPending)
                    Eyebrow("Flags")
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        BeFlag("check-circle", "Active", active) { active = it }
                        BeFlag("star", "Favorite", pinned) { pinned = it }
                        BeFlag("drop-half", "Decaf", decaf) { decaf = it }
                    }
                    Text(
                        "Active selects this bag on Brew. A favorite stays on the brew strip; decaf is a filter facet.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }

                BeBlock("02", "Roast & mix", "Roast level drives the freshness window.") {
                    BeRow("Roast level", "1 = light · 10 = dark", stack = true) {
                        RoastPicker(roast) { roast = it; roastSet = true }
                    }
                    BeRow("Mix", "Single origin or blend.") {
                        CremaSegmentedButton(options = MIX_OPTIONS, value = mixSel, onChange = { mixSel = it })
                    }
                    BeRow("Roast type", "What it's roasted for.") {
                        CremaSegmentedButton(options = ROASTTYPE_OPTIONS, value = roastTypeSel, onChange = { roastTypeSel = it })
                    }
                }

                BeBlock("03", "Dates", "Roast date drives the freshness signal everywhere else.") {
                    val today = java.time.LocalDate.now().toString()
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Box(Modifier.weight(1f)) { CremaDateField(roasted, { roasted = it }, "Roasted on", maxDate = today) }
                        Box(Modifier.weight(1f)) { CremaDateField(opened, { opened = it }, "Opened on", minDate = roasted.ifBlank { null }, maxDate = today) }
                    }
                    if (!datesValid) {
                        Text(
                            "Opened date can't be before the roast date.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                    BeRow("Frozen storage", "Pauses the off-roast clock.") { CremaSwitch(frozen, { frozen = it }) }
                    BeRow("Archived", "Hide this bag from the active grid.") { CremaSwitch(archived, { archived = it }) }
                }

                BeBlock("04", "Bag & Grind", "Bag size auto-debits per shot. Grind is saved per grinder; ★ is the grinder Brew switches to when you pick this bag.") {
                    BeRow("Bag size", stack = true) {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            CremaStepper(value = bagSize, unit = "g", onChange = { bagSize = it }, step = 10.0, min = 0.0, max = 2000.0, fmt = { fmt("%.0f", it) })
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                BAG_PRESETS.forEach { g -> PresetChip(g, bagSize.toInt() == g) { bagSize = g.toDouble() } }
                            }
                        }
                    }
                    BeRow("Remaining", stack = true) {
                        CremaStepper(value = shownRemaining, unit = "g", onChange = { remaining = it; remainingTouched = true }, step = 5.0, min = 0.0, max = 2000.0, fmt = { fmt("%.0f", it) })
                    }
                    // The old Grinder + Grind setting fields stay stored, no longer edited (#488).
                    coffee.crema.ui.beans.BagGrindsEditor(
                        rows = grinds,
                        opened = asOpened.grinds.orEmpty(),
                        grinders = ui.grinders,
                        staged = stagedGrinders,
                        lastGrinds = lastGrinds,
                        onStage = vm::stageGrinderPick,
                        toFix = grindsToFix,
                    remoteNote = ui.remoteBagGrindsNote(),
                    connectedRecordId = vm.connectedGrinderRecordId(),
                    presetsFor = vm::grinderPresetsFor,
                    liveFor = vm::grinderSettingsFor,
                    )
                    // Linked profile — auto-loads when this bean is activated on
                    // Brew/Beans (web BeanEditPage parity). "(missing profile)"
                    // marks a dangling link the user can clear via None.
                    BeRow("Linked profile", sub = "Auto-loads when this bean is selected on Brew.", stack = true) {
                        var lpOpen by remember { mutableStateOf(false) }
                        val lpName = linkedProfileId?.let { lid ->
                            ui.profiles.firstOrNull { it.id == lid }?.name ?: "(missing profile)"
                        } ?: "None"
                        Box {
                            Surface(
                                onClick = { lpOpen = true },
                                shape = RoundedCornerShape(10.dp),
                                color = MaterialTheme.colorScheme.surfaceContainerHigh,
                                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                            ) {
                                Row(
                                    Modifier.padding(horizontal = 14.dp, vertical = 11.dp).widthIn(min = 220.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                ) {
                                    Text(lpName, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface)
                                    PhIcon("caret-down", sizeDp = 14, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                            CremaAnchoredPopup(expanded = lpOpen, onDismiss = { lpOpen = false }) {
                                CremaMenuSurface(Modifier.widthIn(min = 260.dp, max = 340.dp)) {
                                    Column(Modifier.heightIn(max = 320.dp).verticalScroll(rememberScrollState())) {
                                        CremaMenuItem(label = "None", onClick = { lpOpen = false; linkedProfileId = null })
                                        ui.profiles.forEach { p ->
                                            CremaMenuItem(label = p.name, onClick = { lpOpen = false; linkedProfileId = p.id })
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                BeBlock("05", "Origin", "Free text. For blends, separate components with a slash.") {
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Box(Modifier.weight(1f)) { BeField("Country", country) { country = it } }
                        Box(Modifier.weight(1f)) { BeField("Region", region) { region = it } }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Box(Modifier.weight(1f)) { BeField("Farm / co-op", farm) { farm = it } }
                        Box(Modifier.weight(1f)) { BeField("Variety", variety) { variety = it } }
                    }
                    BeField("Farmer", farmer) { farmer = it }
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Box(Modifier.weight(1f)) { BeField("Elevation", elevation) { elevation = it } }
                        Box(Modifier.weight(1f)) { BeField("Processing", processing) { processing = it } }
                    }
                    BeField("Harvest time", harvestTime) { harvestTime = it }
                }

                BeBlock("06", "Tasting", "How the bag is drinking — surfaces on the brew card and history.") {
                    BeField("Score — number, letter grade, whatever you log", qualityScore) { qualityScore = it }
                    BeRow("Rating", stack = true) { CremaStarRating(rating, onChange = { rating = it }) }
                    BeField("Tasting notes", tastingNotes, singleLine = false) { tastingNotes = it }
                }

                BeBlock("07", "Buy again", "Where the bag was bought, what it cost, and a link for reordering.") {
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Box(Modifier.weight(1f)) { BeField("Place of purchase", placeOfPurchase) { placeOfPurchase = it } }
                        Box(Modifier.weight(1f)) {
                            CremaTextField(
                                value = cost,
                                onValueChange = { cost = it },
                                label = "Cost",
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                    }
                    BeField("Product URL", url) { url = it }
                }

                BeBlock("08", "Notes", "Anything else worth remembering about this bag.") {
                    BeField("Notes", notes, singleLine = false) { notes = it }
                }
            }
        }
    }
}

// ── Form helpers ─────────────────────────────────────────────────────────────

/** A numbered section: a hairline rule, a mono number + serif title + sub, then body. */
@Composable
private fun BeBlock(n: String, title: String, sub: String, content: @Composable ColumnScope.() -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Text(n, style = MaterialTheme.typography.bodyMedium.copy(fontFamily = JetBrainsMono), color = MaterialTheme.colorScheme.primary.copy(alpha = 0.7f))
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(title, style = MaterialTheme.typography.titleLarge, color = MaterialTheme.colorScheme.onSurface)
                Text(sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        content()
    }
}

/** A label (+ optional sub) paired with a control — side-by-side, or stacked. */
@Composable
private fun BeRow(label: String, sub: String? = null, stack: Boolean = false, control: @Composable () -> Unit) {
    if (stack) {
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            BeLabel(label, sub)
            control()
        }
    } else {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Box(Modifier.weight(1f)) { BeLabel(label, sub) }
            control()
        }
    }
}

@Composable
private fun BeLabel(label: String, sub: String?) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(label, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurface)
        if (sub != null) Text(sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun BeField(label: String, value: String, singleLine: Boolean = true, onChange: (String) -> Unit) {
    // Label-above filled input (CremaTextField) — the PWA form style, replacing
    // M3's floating-label OutlinedTextField across every editor field at once.
    CremaTextField(
        value = value,
        onValueChange = onChange,
        label = label,
        singleLine = singleLine,
        minLines = if (singleLine) 1 else 3,
        modifier = Modifier.fillMaxWidth(),
    )
}

/** Left-rail bag photo: the stored photo (web BeanEditPage hero), or the
 *  roaster-mark well, with camera / gallery / remove controls. */
@Composable
private fun BeanPhotoEditor(vm: MainViewModel, bean: Bean, roaster: String) {
    val picker = rememberBeanPhotoPicker(
        beanId = bean.id,
        newCameraUri = vm::newCameraOutputUri,
        onPicked = vm::setBeanImageFromUri,
    )
    val hasPhoto = bean.imageRef != null
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        BeanPhotoBox(
            beanId = bean.id,
            imageRef = bean.imageRef,
            updatedAt = bean.updatedAt,
            modifier = Modifier.fillMaxWidth().height(120.dp).clip(RoundedCornerShape(14.dp)),
            fallback = { BeanMarkWell(roaster) },
        )
        Text(roaster.ifBlank { "No roaster" }, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurface)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            CremaButton(
                onClick = { picker.takePhoto() },
                modifier = Modifier.weight(1f),
                variant = CremaButtonVariant.Tonal,
                icon = "camera",
                label = if (hasPhoto) "Retake" else "Camera",
            )
            CremaButton(
                onClick = { picker.pickFromGallery() },
                modifier = Modifier.weight(1f),
                variant = CremaButtonVariant.Outlined,
                icon = "image",
                label = "Gallery",
            )
        }
        if (hasPhoto) {
            CremaButton(onClick = { vm.clearBeanImage(bean.id) }, variant = CremaButtonVariant.Text, danger = true, icon = "trash", label = "Remove photo")
        } else {
            Text("Add a bag photo — take one or pick from your gallery.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** The roaster-mark hero well — the no-photo fallback (full-bleed tone square +
 *  the big two-letter mark; shared roasterMark/roasterTone, see RoasterMark.kt). */
@Composable
private fun BeanMarkWell(roaster: String) {
    Box(
        Modifier.fillMaxWidth().height(120.dp).clip(RoundedCornerShape(14.dp))
            .background(roasterTone(roaster.ifBlank { null })),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            roasterMark(roaster.ifBlank { null }),
            style = MaterialTheme.typography.displayMedium.copy(fontWeight = FontWeight.SemiBold),
            color = Color(0xFFF4EDE3),
        )
    }
}

/** A flag pill: icon + label + switch (Active / Pinned / Decaf). */
@Composable
private fun BeFlag(icon: String, label: String, on: Boolean, onToggle: (Boolean) -> Unit) {
    Row(
        Modifier
            .clip(RoundedCornerShape(999.dp))
            .background(if (on) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainerHigh)
            .padding(start = 12.dp, end = 6.dp, top = 4.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        PhIcon(icon, sizeDp = 16, tint = if (on) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurfaceVariant)
        Text(label, style = MaterialTheme.typography.labelLarge, color = if (on) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurface)
        CremaSwitch(on, onToggle)
    }
}

/** A bag-size preset chip. */
@Composable
private fun PresetChip(value: Int, selected: Boolean, onClick: () -> Unit) {
    Box(
        Modifier
            .clip(RoundedCornerShape(8.dp))
            .background(if (selected) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainerHigh)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 6.dp),
    ) {
        Text("$value", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurface)
    }
}

/** Tag input — removable chips over an "Add tag" field. Commits on IME Done and
 *  focus loss; the field text lives in [pending] so Save can commit it too
 *  (geota/crema#73). */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun TagChips(tags: SnapshotStateList<String>, pending: MutableState<String>) {
    var input by pending
    if (tags.isNotEmpty()) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            tags.toList().forEach { tag ->
                InputChip(
                    selected = false,
                    onClick = { tags.remove(tag) },
                    label = { Text(tag) },
                    trailingIcon = { Text("✕", style = MaterialTheme.typography.labelMedium) },
                )
            }
        }
    }
    OutlinedTextField(
        value = input,
        onValueChange = { input = it },
        label = { Text("Add tag") },
        singleLine = true,
        modifier = Modifier
            .fillMaxWidth()
            .onFocusChanged { if (!it.isFocused) commitPendingTag(tags, pending) },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(
            onDone = { commitPendingTag(tags, pending) },
        ),
    )
}
