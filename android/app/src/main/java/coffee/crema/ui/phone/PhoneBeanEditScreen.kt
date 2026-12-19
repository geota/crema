package coffee.crema.ui.phone

import coffee.crema.ui.fmt
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.KeyboardType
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
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.*
import coffee.crema.ui.phone.components.CremaEdge
import coffee.crema.ui.phone.components.CremaOverflowSheet
import coffee.crema.ui.phone.components.CremaPhoneBackBar
import coffee.crema.ui.phone.components.SheetItem

/*
 * PhoneBeanEditScreen — the pushed bean editor (DESIGN §3.8; port of
 * prototype/phone/phone-editors.jsx BeanEdit), wired to the SAME save seam as
 * the tablet editor (vm.updateBean maps the whole state onto the core Bean).
 *
 * Eight numbered sections: 01 Identity · 02 Roast & mix (1–10 RoastPicker) ·
 * 03 Dates · 04 Bag & grind (+ linked profile) · 05 Origin · 06 Tasting ·
 * 07 Buy again · 08 Notes.
 */
@Composable
fun PhoneBeanEditScreen(vm: MainViewModel, onBack: () -> Unit) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val bean = ui.beans.firstOrNull { it.id == ui.editingBeanId }
        ?: ui.draftBean?.takeIf { it.id == ui.editingBeanId }

    if (bean == null) {
        Scaffold(
            topBar = { CremaPhoneBackBar(title = "Bean editor", onBack = onBack) },
            containerColor = MaterialTheme.colorScheme.background,
        ) { inner ->
            Box(Modifier.padding(inner).fillMaxSize(), contentAlignment = Alignment.Center) {
                // Deleted elsewhere while open (a sync, another device): say so (PLAN follow-up 10).
                Text(coffee.crema.ui.screens.beanEditorEmptyText(ui.editingBeanGone), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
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

    // Bag photo capture (Phase C) — launchers + the action bottom sheet.
    val photoPicker = rememberBeanPhotoPicker(
        beanId = bean.id,
        newCameraUri = vm::newCameraOutputUri,
        onPicked = vm::setBeanImageFromUri,
    )
    var photoSheet by remember { mutableStateOf(false) }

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
            vm.setActiveBean(null)
        }
        onBack()
    }

    Scaffold(
        topBar = {
            CremaPhoneBackBarWithSave(
                breadcrumb = "Beans",
                title = if (isNew) "New bean" else "Edit bean",
                saveEnabled = datesValid && name.isNotBlank(),
                onCancel = confirmLeave,
                onSave = save,
            )
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { inner ->
        Column(
            Modifier
                .padding(inner)
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = CremaEdge)
                .padding(bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Spacer(Modifier.height(2.dp))

            // 01 · Identity
            NumberedGroup("01", "Identity") {
                if (vizState.signedIn) {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("Visualizer catalogue", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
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
                Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    // Tap the avatar to take / pick / remove a bag photo.
                    Box(
                        Modifier.size(64.dp).clip(RoundedCornerShape(14.dp)).clickable { photoSheet = true },
                        contentAlignment = Alignment.BottomEnd,
                    ) {
                        BeanAvatar(
                            beanId = bean.id, imageRef = bean.imageRef, updatedAt = bean.updatedAt,
                            fallbackName = roaster.ifBlank { name.ifBlank { "?" } },
                            sizeDp = 64, cornerDp = 14, fontSize = 22.sp,
                        )
                        Box(
                            Modifier.padding(3.dp).size(20.dp).clip(RoundedCornerShape(999.dp))
                                .background(MaterialTheme.colorScheme.primary),
                            contentAlignment = Alignment.Center,
                        ) {
                            PhIcon("camera", sizeDp = 12, tint = MaterialTheme.colorScheme.onPrimary)
                        }
                    }
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(9.dp)) {
                        CremaTextField(value = name, onValueChange = { name = it }, placeholder = "Bean name *")
                        CremaTextField(value = roaster, onValueChange = { roaster = it }, placeholder = "Roaster")
                    }
                }
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Tags", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    PhoneTagChips(tags, tagPending)
                }
                EdRow("Active bean", sub = "Selected on Brew") { CremaSwitch(active, { active = it }) }
                EdRow("Favourite", sub = "Star in the library") { CremaSwitch(pinned, { pinned = it }) }
                EdRow("Decaf") { CremaSwitch(decaf, { decaf = it }) }
            }

            // 02 · Roast & mix
            NumberedGroup("02", "Roast & mix") {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "Roast level · 1 light → 10 dark",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    RoastPicker(value = roast, onChange = { roast = it; roastSet = true })
                }
                EdRow("Mix") {
                    CremaSegmentedButton(
                        options = listOf(SegOption("single", "Single"), SegOption("blend", "Blend")),
                        value = mixSel,
                        onChange = { mixSel = it },
                    )
                }
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Roast type", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    CremaSegmentedButton(
                        options = listOf(
                            SegOption("", "None"),
                            SegOption("espresso", "Espresso"),
                            SegOption("filter", "Filter"),
                            SegOption("omni", "Omni"),
                        ),
                        value = roastTypeSel,
                        onChange = { roastTypeSel = it },
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }

            // 03 · Dates
            NumberedGroup("03", "Dates") {
                CremaDateField(value = roasted, onValueChange = { roasted = it }, label = "Roasted on", maxDate = java.time.LocalDate.now().toString())
                CremaDateField(
                    value = opened, onValueChange = { opened = it }, label = "Opened on",
                    minDate = roasted.ifBlank { null }, maxDate = java.time.LocalDate.now().toString(),
                )
                if (!datesValid) {
                    Text(
                        "Opened can't precede the roast date.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                EdRow("Frozen storage", sub = "Pauses the off-roast clock") { CremaSwitch(frozen, { frozen = it }) }
                EdRow("Archived", sub = "Hide from the active list") { CremaSwitch(archived, { archived = it }) }
            }

            // 04 · Bag & grind
            NumberedGroup("04", "Bag & grind") {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    EdRow("Bag size") {
                        CremaStepper(value = bagSize, unit = "g", step = 10.0, min = 0.0, max = 2000.0, fmt = { fmt("%.0f", it) }, onChange = { bagSize = it }, style = CremaStepperStyle.BareCompact)
                    }
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        BAG_PRESETS.forEach { g ->
                            val on = bagSize.toInt() == g
                            Box(
                                Modifier
                                    .weight(1f)
                                    .clip(RoundedCornerShape(8.dp))
                                    .background(if (on) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainerHighest)
                                    .clickable { bagSize = g.toDouble() }
                                    .padding(vertical = 6.dp),
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    "$g",
                                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.5.sp),
                                    color = if (on) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                    }
                }
                EdRow("Remaining") {
                    // Fixed cap, NOT bagSize: quick-added/imported bags have bagSize = 0,
                    // and the stepper clamps every edit through it — which froze Remaining
                    // at 0 (tablet + web use a fixed cap for the same reason, issue #14).
                    CremaStepper(value = shownRemaining, unit = "g", step = 5.0, min = 0.0, max = 2000.0, fmt = { fmt("%.0f", it) }, onChange = { remaining = it; remainingTouched = true }, style = CremaStepperStyle.BareCompact)
                }
                Text(
                    "Bag size auto-debits per shot. Grind is saved per grinder; ★ is the grinder Brew switches to for this bag.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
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
                    compact = true,
                )
                // Linked profile — bean → profile auto-load (feature parity with web/tablet).
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Linked profile", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    var pickerOpen by remember { mutableStateOf(false) }
                    val linked = ui.profiles.firstOrNull { it.id == linkedProfileId }
                    Box {
                        Surface(
                            onClick = { pickerOpen = true },
                            shape = RoundedCornerShape(8.dp),
                            color = MaterialTheme.colorScheme.surfaceContainerHigh,
                            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Row(
                                Modifier.padding(horizontal = 12.dp, vertical = 11.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    linked?.name ?: "None — keep the loaded profile",
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = if (linked != null) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                                    modifier = Modifier.weight(1f),
                                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                                )
                                PhIcon("caret-down", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                        CremaAnchoredPopup(expanded = pickerOpen, onDismiss = { pickerOpen = false }) {
                            CremaMenuSurface(Modifier.widthIn(min = 260.dp, max = 320.dp).heightIn(max = 360.dp)) {
                                Column(Modifier.verticalScroll(rememberScrollState())) {
                                    CremaMenuItem(
                                        label = "None — keep the loaded profile",
                                        onClick = { linkedProfileId = null; pickerOpen = false },
                                        active = linkedProfileId == null,
                                        showCheck = true,
                                    )
                                    ui.profiles.filter { it.id !in ui.hiddenProfileIds }.forEach { p ->
                                        CremaMenuItem(
                                            label = p.name,
                                            onClick = { linkedProfileId = p.id; pickerOpen = false },
                                            active = linkedProfileId == p.id,
                                            showCheck = true,
                                        )
                                    }
                                }
                            }
                        }
                    }
                    Text(
                        "Setting this bean active also loads this profile on Brew.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }

            // 05 · Origin
            NumberedGroup("05", "Origin") {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    CremaTextField(value = country, onValueChange = { country = it }, label = "Country", placeholder = "Ethiopia", modifier = Modifier.weight(1f))
                    CremaTextField(value = region, onValueChange = { region = it }, label = "Region", placeholder = "Guji", modifier = Modifier.weight(1f))
                }
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    CremaTextField(value = farm, onValueChange = { farm = it }, label = "Farm / co-op", placeholder = "Halo Hartume", modifier = Modifier.weight(1f))
                    CremaTextField(value = variety, onValueChange = { variety = it }, label = "Variety", placeholder = "Heirloom", modifier = Modifier.weight(1f))
                }
                CremaTextField(value = farmer, onValueChange = { farmer = it }, label = "Farmer", placeholder = "Tarekech Geleta", modifier = Modifier.fillMaxWidth())
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    CremaTextField(value = elevation, onValueChange = { elevation = it }, label = "Elevation", placeholder = "1900 masl", modifier = Modifier.weight(1f))
                    CremaTextField(value = processing, onValueChange = { processing = it }, label = "Process", placeholder = "Natural", modifier = Modifier.weight(1f))
                }
                CremaTextField(value = harvestTime, onValueChange = { harvestTime = it }, label = "Harvest time", placeholder = "Nov 2025", modifier = Modifier.fillMaxWidth())
            }

            // 06 · Tasting
            NumberedGroup("06", "Tasting") {
                EdRow("Rating") {
                    CremaStarRating(rating, onChange = { rating = it }, touchDp = 36)
                }
                CremaTextField(
                    value = qualityScore,
                    onValueChange = { qualityScore = it },
                    label = "Score",
                    placeholder = "88, A- — any format",
                )
                CremaTextField(
                    value = tastingNotes,
                    onValueChange = { tastingNotes = it },
                    label = "Tasting notes",
                    placeholder = "Red fruit, cocoa, juicy acidity…",
                    singleLine = false,
                    minLines = 3,
                )
            }

            // 07 · Buy again
            NumberedGroup("07", "Buy again") {
                CremaTextField(value = placeOfPurchase, onValueChange = { placeOfPurchase = it }, label = "Place of purchase", placeholder = "Roastery website · Cafe · Subscription")
                CremaTextField(
                    value = cost,
                    onValueChange = { cost = it },
                    label = "Cost",
                    placeholder = "What you paid",
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                )
                CremaTextField(value = url, onValueChange = { url = it }, label = "Product URL", placeholder = "https://…")
            }

            // 08 · Notes
            NumberedGroup("08", "Notes") {
                CremaTextField(
                    value = notes,
                    onValueChange = { notes = it },
                    placeholder = "Dial-in notes, storage, anything worth remembering.",
                    singleLine = false,
                    minLines = 3,
                )
            }
        }
    }

    // Bag photo — take / pick / remove (Phase C).
    if (photoSheet) {
        val hasPhoto = bean.imageRef != null
        CremaOverflowSheet(
            title = "Bag photo",
            items = buildList {
                add(SheetItem("camera", if (hasPhoto) "Retake photo" else "Take photo") { photoPicker.takePhoto() })
                add(SheetItem("image", "Choose from gallery") { photoPicker.pickFromGallery() })
                if (hasPhoto) add(SheetItem("trash", "Remove photo", danger = true) { vm.clearBeanImage(bean.id) })
            },
            onDismiss = { photoSheet = false },
        )
    }
}

// Numbered section group (proto .pe-group-h "01 · Identity").
@Composable
private fun NumberedGroup(n: String, title: String, content: @Composable ColumnScope.() -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            Modifier.padding(start = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                n,
                style = MaterialTheme.typography.labelSmall.copy(
                    fontFamily = coffee.crema.ui.theme.JetBrainsMono,
                    fontSize = 10.5.sp,
                ),
                color = MaterialTheme.colorScheme.primary.copy(alpha = 0.7f),
            )
            Eyebrow(title)
        }
        Surface(
            shape = RoundedCornerShape(14.dp),
            color = MaterialTheme.colorScheme.surfaceContainer,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(14.dp), content = content)
        }
    }
}
