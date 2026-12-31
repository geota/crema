package coffee.crema.ui

import android.app.Application
import coffee.crema.history.StoredShot
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.contentOrNull

/**
 * The recipe library, the recipe and custom-method editors, the recipe
 * runner's cues and the Brew Log draft — extracted from MainViewModel
 * (breakup step 3). Cues render as a tone + vibration; no DE1 write ever
 * originates here.
 *
 * Like [LibraryController] it keeps no State flow of its own for the rows:
 * recipes, custom methods and the save-method prompt live in
 * [MainUiState], read and written SYNCHRONOUSLY through [uiFlow]/[updateUi].
 * The editor drafts and the Brew Log draft are its own flows, which the VM
 * re-exposes. It owns the recipe store.
 */
internal class GuidedBrewController(
    private val app: Application,
    private val scope: CoroutineScope,
    /** This device's own UI snapshot (the VM's `_ui`). */
    private val uiFlow: StateFlow<MainUiState>,
    /** The UI snapshot as the screens show it (spec §7.2). */
    private val effectiveState: () -> MainUiState,
    /** Synchronously update the UI snapshot (the VM's `_ui.update`). */
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    /** Persist the app prefs (the last Brew Log method rides on them). */
    private val persistPrefs: () -> Unit,
    /** Record a manual brew; debits the bag ([LibraryController.addManualBrew]). */
    private val addManualBrew: (LibraryController.ManualBrewInput) -> StoredShot,
    /** Re-tag a logged brew with a method id + label ([LibraryController.retagBrewMethod]). */
    private val retagBrewMethod: (shotId: String, method: String, label: String) -> Unit,
    /** Surface a user-facing message (the VM's snackbar channel). */
    private val notify: (String) -> Unit,
    private val log: (String) -> Unit,
    /** Every history row, newest first: the store's (#310 A3b), never the UI state's. */
    private val historyRows: () -> List<coffee.crema.history.ShotRow> = { emptyList() },
) {
    private fun uiState(): MainUiState = uiFlow.value

    private val _methodEdit = MutableStateFlow<coffee.crema.ui.brewlog.MethodEditDraft?>(null)
    /**
     * The recipe library (recipes-unified §8, R12): the unified store, read
     * and written through the core. Today's screens read its `BrewRecipe`
     * projections from [MainUiState.brewLibrary]; the runner reads
     * [RecipeLibraryStore.docJson] ([recipeDocJson]).
     */
    internal val recipes = coffee.crema.brew.RecipeLibraryStore(app.filesDir, scope, drinkProfiles = { drinkProfiles(uiState()) })

    /**
     * The recipe editor on the core's `RecipeEditorView` (recipes-unified §6,
     * R11): any recipe, as its document. Saves go to [recipes] whole.
     */
    val docEdits = coffee.crema.ui.recipes.RecipeDocEdits(
        core = { f: String, j: String -> coffee.crema.core.recipeCall(f, j) },
        facts = ::recipeFacts,
        units = { coffee.crema.core.ViewUnits(weight = uiState().weightUnit, temp = uiState().tempUnit) },
        docOf = { id -> recipes.docJson(id) },
        putDoc = { json -> recipes.putDoc(json).also { ok -> if (ok) syncLibrary() else notify(DOC_NOT_SAVED) } },
        remove = { id -> recipes.remove(id).also { ok -> if (ok) syncLibrary() } },
        newId = { coffee.crema.core.newRecipeId() },
        clock = System::currentTimeMillis,
    )

    /** "Update … from this" (#863), over the same store as the editor. */
    val docUpdates = coffee.crema.ui.recipes.RecipeUpdates(
        core = { f: String, j: String -> coffee.crema.core.recipeCall(f, j) },
        facts = ::recipeFacts,
        units = { coffee.crema.core.ViewUnits(weight = uiState().weightUnit, temp = uiState().tempUnit) },
        // A built-in is read-only: never offered.
        docOf = { id -> if (recipes.isBuiltin(id)) null else recipes.docJson(id) },
        putDoc = { json -> recipes.putDoc(json).also { ok -> if (ok) syncLibrary() } },
        notify = notify,
        clock = System::currentTimeMillis,
    )

    /** Every recipe as History's Recipe section asks (§4.6); null when the library couldn't be read. */
    fun recipeDetailRows(): List<coffee.crema.core.RunDetailRecipe>? = coffee.crema.ui.recipes.RunSections.libraryOf(recipes)

    /** What the editor checks a recipe against: the library's ids and the scales connected now. */
    private fun recipeFacts(): coffee.crema.core.RecipeFacts {
        val s = uiState()
        return coffee.crema.core.RecipeFacts(
            library = coffee.crema.core.RecipeLibraryFacts(
                profileIds = s.profiles.map { it.id },
                openCoffeeKeys = coffee.crema.ui.recipes.openCoffees(s).map { it.key },
                grinderIds = s.grinders.filter { it.deletedAt == null }.map { it.id },
                grinderModels = s.grinders.filter { it.deletedAt == null }.mapNotNull { it.presetId },
            ),
            device = coffee.crema.core.RecipeDeviceFacts(
                scales = RecipeScale.connectedScales(recipeScaleConnected),
                // Its own row says when the milk can't set the time, and why (SteamStepRows).
                steamCalibrated = true,
            ),
        )
    }

    /** Whether a scale role is connected now; the VM sets it. */
    internal var recipeScaleConnected: (coffee.crema.core.DeviceRole) -> Boolean = { false }
    /**
     * The open Log-brew form's draft, or null. VM-held (not a screen
     * `remember`) so it survives rotation and the phone↔tablet host swap:
     * the phone's pushed `log-brew` route and the tablet's side sheet on the
     * owning tab render this same draft (see [NavRestore.restoreRoute]).
     */
    private val _logBrew = MutableStateFlow<coffee.crema.ui.brewlog.BrewLogDraft?>(null)
    val logBrew: StateFlow<coffee.crema.ui.brewlog.BrewLogDraft?> = _logBrew.asStateFlow()

    /**
     * Read the recipe library from disk into the UI state: the unified store,
     * migrating the old guided-brew store once (the core's legacy cleanup of
     * untouched "… classic" starters included).
     */
    suspend fun loadRecipes() {
        val loaded = recipes.load()
        if (loaded.migrated) {
            log("Recipes: ${loaded.migratedCount} guided brews migrated to the unified library" + if (loaded.wrote) "" else " (written at the next change)")
        }
        if (loaded.frozen) log("Recipes: the library couldn't be read; nothing is saved over it this session")
        syncLibrary()
    }

    /**
     * Mirror the store into the UI state: the rows today's screens can show
     * whole (tombstones included), each used method's default as the old
     * per-method pointers read, the hidden built-ins, the custom methods and
     * the migration notice.
     */
    private fun syncLibrary() {
        coffee.crema.brew.CustomMethods.all = recipes.customMethods
        val records = recipes.viewRecords()
        val order = recipes.libraryOrder(records)
        val picker = recipes.phonePicker(records)
        val favorites = recipes.ownFavorites + recipes.builtinFavorites.keys
        updateUi {
            it.copy(brewLibrary = it.brewLibrary.copy(
                libraryOrder = order,
                favoriteRecipes = favorites,
                builtinPins = recipes.builtinFavorites,
                brewRecipes = recipes.shown,
                lastRecipeByMethod = recipes.defaultsByMethod(),
                hiddenBuiltinRecipes = recipes.hiddenBuiltinIds,
                builtinRecipes = recipes.builtins,
                customMethods = recipes.customMethods,
                migrationNotice = recipes.migrationNotice,
                docRecipes = recipes.docOnly().map { docEdits.card(it.id.orEmpty(), it.name.orEmpty(), it.method) } + drinkCards(),
                phonePicker = picker,
                drinkProfiles = drinkProfiles(it),
                unusableRecipes = recipes.unusable().map { UnusableRecipe(it.id.orEmpty(), it.name.orEmpty(), it.unusable.orEmpty()) },
            ))
        }
        onLibraryChange()
    }

    /** The built-in drinks as cards (#1488). */
    private fun drinkCards(): List<DocRecipe> {
        val key = recipes.drinks() to (uiState().weightUnit to uiState().tempUnit)
        val cards = drinkCards?.takeIf { it.first == key }?.second
            ?: key.first.map(::drinkCard).also { drinkCards = key to it }
        return cards.map { it.copy(lastUsedAt = recipes.builtinLastUsedAt[it.id]) }
    }

    /** The last [drinkCards] and what they were read from: every change to the library asks again. */
    @Volatile private var drinkCards: Pair<Any, List<DocRecipe>>? = null

    private fun drinkCard(d: kotlinx.serialization.json.JsonObject): DocRecipe {
        fun text(key: String) = (d[key] as? kotlinx.serialization.json.JsonPrimitive)?.contentOrNull
        return docEdits.card(text("id").orEmpty(), text("name").orEmpty(), method = null).copy(
            builtin = true,
            notes = text("notes"),
            credit = text("credit"),
            sourceUrl = text("sourceUrl"),
        )
    }

    /**
     * A recipe as the core runs it (the unified shape, JSON): the stored row,
     * or a built-in converted by the core. Null for an unknown or deleted id,
     * or a row this build keeps opaque (it never runs).
     */
    fun recipeDocJson(id: String): String? = recipes.docJson(id)

    /** Store [doc] as the person's own recipe called [name]; its id, or null. */
    fun saveRecipeCopy(doc: String, name: String): String? = docEdits.saveCopy(doc, name)?.also { syncLibrary() }

    /** Store recipe [doc] whole (Brew's Save, #1390); false when it wasn't. */
    fun putRecipeDoc(doc: String): Boolean = recipes.putDoc(doc).also { if (it) syncLibrary() }

    /** A recipe changed here: what Save would write may have too. */
    var onLibraryChange: () -> Unit = {}

    /** Hide the migration notice ("Your guided brews are recipes now") everywhere it shows. */
    fun dismissMigrationNotice() {
        recipes.dismissMigrationNotice()
        syncLibrary()
    }

    /** Seed the recipe library from disk and keep the custom-method label
     *  fallback current. Called from the VM's `init`, where this used to run. */
    fun load() {
        // Seed the recipe library from disk — cheap (a handful of rows).
        // Not under an erase another ViewModel still runs (review-947 follow-up 1).
        scope.launch {
            coffee.crema.persist.StoreLock.awaitFree()
            loadRecipes()
            // A built-in drink's shot follows the bag and Brew's profile (#1488).
            uiFlow.map { drinkProfiles(it) }.distinctUntilChanged()
                .collect { now -> if (now != uiState().brewLibrary.drinkProfiles) syncLibrary() }
        }
        // Rows saved with a custom method snapshot its label; keep the
        // id → label fallback current for methods this device doesn't know.
        scope.launch {
            uiFlow.map { it.history.version }.distinctUntilChanged()
                // Over every row: off the main thread.
                .map {
                    buildMap {
                        historyRows().forEach { r ->
                            val id = r.brewMethod?.trim()?.lowercase() ?: return@forEach
                            val label = r.brewMethodLabel ?: return@forEach
                            if (coffee.crema.brew.isCustomMethodId(id) && id !in this) put(id, label)
                        }
                    }
                }
                .flowOn(kotlinx.coroutines.Dispatchers.Default)
                .collect { coffee.crema.brew.CustomMethods.snapshotLabels = it }
        }
    }

    // ── Recipe library ───────────────────────────────────────────────

    /**
     * Clone [id] (a user recipe or a built-in) into an editable copy — the
     * core's `duplicate_recipe`: fresh id, "<name> (copy)", credit "Adapted
     * from …" — and persist it. The Profiles Duplicate / "Duplicate to edit"
     * door. Returns the copy so the caller can open the editor.
     */
    fun duplicateBrewRecipe(id: String): coffee.crema.core.BrewRecipe? =
        recipes.duplicate(id).also { syncLibrary() }

    /** Whether [id] is a built-in (read-only) recipe. */
    fun isBuiltinRecipe(id: String): Boolean = recipes.isBuiltin(id)

    /** Whether [id] is a built-in drink (#1488): it has no `BrewRecipe`, its copy is the document's. */
    fun isBuiltinDrink(id: String): Boolean = recipes.isBuiltin(id) && recipes.get(id) == null

    /**
     * Tombstone a user recipe (an opaque one too); a method it was the
     * default of falls back to its next most recent. Built-ins can't be deleted.
     */
    fun deleteBrewRecipe(id: String) {
        if (!recipes.remove(id)) return
        syncLibrary()
    }

    /** Hide (true) or restore (false) a built-in recipe in the library + picker. */
    fun setBuiltinRecipeHidden(id: String, hidden: Boolean) {
        if (recipes.setHidden(id, hidden)) syncLibrary()
    }

    /** A recipe card's star, and a built-in's switch in the editor (X108). */
    fun toggleRecipeFavorite(id: String) {
        if (recipes.setFavorite(id, !recipes.isFavorite(id))) syncLibrary()
    }

    /**
     * Make [recipe] its method's default: picked, or by "Make default". A new
     * user recipe is stored; a built-in only moves the pointer.
     */
    fun setDefaultBrewRecipe(recipe: coffee.crema.core.BrewRecipe) {
        recipes.touch(recipe)
        syncLibrary()
    }

    /** Remember recipe [id] as just made: one with no hand-brew form is recent from its Start, as on the web. */
    fun touchRecipe(id: String) {
        recipes.touch(id)
        syncLibrary()
    }

    /** The recipe [method] opens on (pointer, else its default built-in), or null. */
    fun defaultBrewRecipeFor(method: String): coffee.crema.core.BrewRecipe? {
        val st = effectiveState()
        return coffee.crema.brew.RecipeLibraryRules.defaultFor(method, st.brewRecipes, st.builtinRecipes, st.lastRecipeByMethod)
    }

    // ── Your own brewing methods (issue #10 feedback) ────────────────
    //
    // The add / edit dialog's draft is VM-held like the other editors: the
    // phone pushes the `method-edit` route (PhoneNavHost follows the draft),
    // the tablet shows a side sheet over whatever is open, and a rotation
    // across 840dp keeps what was typed (see [NavRestore.restoreRoute]).

    val methodEdit: StateFlow<coffee.crema.ui.brewlog.MethodEditDraft?> = _methodEdit.asStateFlow()

    /** Whether [method] names a custom method that has been deleted. */
    private fun isDeletedCustomMethod(method: String): Boolean =
        coffee.crema.brew.isCustomMethodId(method) &&
            uiState().customMethods.none { it.id == method.trim().lowercase() && it.deletedAt == null }

    /** The tab a [target]'s dialog belongs to (the opener's owning tab). */
    private fun methodEditOwnerTab(target: String): String = when (target) {
        coffee.crema.ui.brewlog.MethodEditTarget.LOG -> _logBrew.value?.owner ?: "history"
        else -> "profiles"
    }

    /** "+ Add method…" from [target] (a [coffee.crema.ui.brewlog.MethodEditTarget]). */
    fun openNewMethod(target: String, label: String = "") {
        _methodEdit.value = coffee.crema.ui.brewlog.MethodEditRules.open(
            target = target,
            ownerTab = methodEditOwnerTab(target),
            session = System.nanoTime(),
            label = label,
        )
    }

    /** Profiles → Your methods → Rename / Edit defaults. */
    fun openEditMethod(id: String) {
        val m = uiState().customMethods.firstOrNull { it.id == id } ?: return
        _methodEdit.value = coffee.crema.ui.brewlog.MethodEditRules.edit(
            target = coffee.crema.ui.brewlog.MethodEditTarget.MANAGE,
            ownerTab = "profiles",
            session = System.nanoTime(),
            m = m,
        )
    }

    fun updateMethodEdit(transform: (coffee.crema.ui.brewlog.MethodEditDraft) -> coffee.crema.ui.brewlog.MethodEditDraft) {
        _methodEdit.update { it?.let(transform) }
    }

    fun setMethodEditStyle(style: coffee.crema.core.BrewMethodStyle) = updateMethodEdit {
        coffee.crema.ui.brewlog.MethodEditRules.withStyle(it, style)
    }

    fun closeMethodEdit() {
        _methodEdit.value = null
    }

    /**
     * Validate + save the dialog's method, then select it where it was asked
     * for (the log form). Returns false — the dialog stays open with the
     * message — on a bad name.
     */
    fun saveMethodEdit(): Boolean {
        val d = _methodEdit.value ?: return false
        val label = coffee.crema.brew.validateCustomMethodLabel(d.label, d.base?.id, uiState().customMethods)
            .getOrElse { e ->
                _methodEdit.value = d.copy(error = e.message)
                return false
            }
        val method = coffee.crema.ui.brewlog.MethodEditRules.toMethod(
            d,
            label,
            coffee.crema.core.newCustomMethodId(),
            System.currentTimeMillis(),
        )
        setCustomMethods(coffee.crema.ui.brewlog.MethodEditRules.upsert(uiState().customMethods, method))
        _methodEdit.value = null
        if (d.isNew && d.target == coffee.crema.ui.brewlog.MethodEditTarget.LOG) reseedLogBrew(method.id)
        return true
    }

    /**
     * Delete a custom method: a tombstone, so past brews keep their name and
     * "Log again" still seeds. Recipes that use it are KEPT — still runnable
     * from Profiles, labelled with the method's name.
     */
    fun deleteCustomMethod(id: String) {
        setCustomMethods(coffee.crema.ui.brewlog.MethodEditRules.tombstone(uiState().customMethods, id, System.currentTimeMillis()))
        if (uiState().lastBrewLogMethod == id) {
            updateUi { it.copy(brewLibrary = it.brewLibrary.copy(lastBrewLogMethod = null)) }
            persistPrefs()
        }
    }

    /** Keep the registry + UI state in step and persist (`brew-methods.json`). */
    private fun setCustomMethods(list: List<coffee.crema.core.CustomBrewMethod>) {
        recipes.setCustomMethods(list)
        coffee.crema.brew.CustomMethods.all = list
        updateUi { it.copy(brewLibrary = it.brewLibrary.copy(customMethods = list)) }
    }

    /**
     * "Save 'X' as a method?" → yes: create the method (percolation; editable
     * later in Profiles) and re-tag that brew with its id + label snapshot. A
     * name that clashes with an existing method re-tags to that one instead.
     */
    fun acceptSaveMethodPrompt() {
        val p = uiState().saveMethodPrompt ?: return
        updateUi { it.copy(brewLibrary = it.brewLibrary.copy(saveMethodPrompt = null)) }
        val existing = uiState().customMethods.firstOrNull {
            it.deletedAt == null && it.label.equals(p.label, ignoreCase = true)
        }
        val method = existing ?: run {
            val label = coffee.crema.brew.validateCustomMethodLabel(p.label, null, uiState().customMethods)
                .getOrElse { e -> notify(e.message ?: "Couldn’t save that method"); return }
            val now = System.currentTimeMillis()
            coffee.crema.core.CustomBrewMethod(
                id = coffee.crema.core.newCustomMethodId(),
                label = label,
                style = coffee.crema.core.BrewMethodStyle.Percolation,
                createdAt = now,
                updatedAt = now,
            ).also { setCustomMethods(uiState().customMethods + it) }
        }
        retagBrewMethod(p.shotId, method.id, method.label)
        if (uiState().lastBrewLogMethod == p.freeText) {
            updateUi { it.copy(brewLibrary = it.brewLibrary.copy(lastBrewLogMethod = method.id)) }
            persistPrefs()
        }
        notify("Saved “${method.label}” as a method")
    }

    fun dismissSaveMethodPrompt() = updateUi { it.copy(brewLibrary = it.brewLibrary.copy(saveMethodPrompt = null)) }

    /** Apply a backup's custom methods (MERGE by id, newer wins / WIPE replaces). */
    fun applyRestoredCustomMethods(methods: List<coffee.crema.core.CustomBrewMethod>, wipe: Boolean): Int {
        if (methods.isEmpty() && !wipe) return 0
        val (list, added) = coffee.crema.ui.brewlog.MethodEditRules.mergeRestored(uiState().customMethods, methods, wipe)
        setCustomMethods(list)
        return added
    }

    /** Erase all data, in memory: the library, its organisation and the notice. The disk half is [eraseStoredData]. */
    fun clearRecipes() {
        recipes.clear()
        syncLibrary()
    }

    /**
     * A restore's methods and recipes (restore-safety step 4, recipes-unified
     * §7.2): the rows the plan leaves (either shape: an old-shape row from an
     * older backup is migrated in place), and when the plan applies them, its
     * defaults (as last-used times), hidden built-ins and built-in
     * favorites. Awaited writes;
     * whether all landed.
     */
    suspend fun restoreRecipes(
        rows: List<kotlinx.serialization.json.JsonElement>,
        methods: List<coffee.crema.core.CustomBrewMethod>,
        defaults: Map<String, String>?,
        hidden: Set<String>?,
        pins: Map<String, UInt>? = null,
    ): Boolean {
        val saved = recipes.restore(rows, methods, defaults, hidden, pins)
        syncLibrary()
        return saved
    }

    /** Erase All Data: the recipe store's files, the old store's included. */
    suspend fun eraseStoredData() = recipes.erase()

    // ── Cues ─────────────────────────────────────────────────────────

    /**
     * Render one cue of the recipe runner as a short tone + vibration. Best-effort
     * on both legs — a cue is advisory by definition. Tones ride the
     * notification stream (kitchen volume), vibration uses the default
     * amplitude; devices without a vibrator (most tablets) get tone-only.
     */
    internal fun playBrewCue(kind: String) {
        val st = uiState()
        onCueForTest?.invoke(kind)
        if (coffee.crema.ui.brewlog.BrewCueDefaults.soundOn(st.brewCueSound)) playBrewTone(kind)
        if (coffee.crema.ui.brewlog.BrewCueDefaults.hapticsOn(st.brewCueHaptics)) playBrewHaptic(kind)
    }

    /** Test seam: each cue as it plays. */
    @androidx.annotation.VisibleForTesting
    @Volatile internal var onCueForTest: ((String) -> Unit)? = null

    private fun playBrewTone(kind: String) {
        runCatching {
            val tone = android.media.ToneGenerator(android.media.AudioManager.STREAM_NOTIFICATION, 70)
            when (kind) {
                "approach" -> tone.startTone(android.media.ToneGenerator.TONE_PROP_BEEP, 120)
                "boundary" -> tone.startTone(android.media.ToneGenerator.TONE_PROP_BEEP2, 220)
                "step" -> tone.startTone(android.media.ToneGenerator.TONE_PROP_ACK, 180)
                "done" -> tone.startTone(android.media.ToneGenerator.TONE_CDMA_CONFIRM, 400)
            }
            // Release after the tone has played out.
            scope.launch {
                kotlinx.coroutines.delay(600)
                runCatching { tone.release() }
            }
        }
    }

    private fun playBrewHaptic(kind: String) {
        runCatching {
            val vibrator = androidx.core.content.ContextCompat.getSystemService(
                app,
                android.os.Vibrator::class.java,
            )
            val pattern = when (kind) {
                "approach" -> longArrayOf(0, 60)
                "boundary" -> longArrayOf(0, 80, 60, 80)
                "step" -> longArrayOf(0, 120)
                else -> longArrayOf(0, 100, 60, 100, 60, 160)
            }
            vibrator?.vibrate(android.os.VibrationEffect.createWaveform(pattern, -1))
        }
    }

    // ── Brew Log (issue #10) ─────────────────────────────────────────
    /** Open the form on [owner]'s tab — seeded from [prefill] ("Log again") or [beanId]'s bag. */
    fun openLogBrew(owner: String, prefill: coffee.crema.history.ShotMeta? = null, beanId: String? = null) {
        val s = effectiveState()
        _logBrew.value = coffee.crema.ui.brewlog.BrewLogSeeds.open(
            owner = owner,
            history = historyRows(),
            activeBeanId = s.activeBeanId,
            prefill = prefill,
            prefillBeanId = beanId,
            lastUsedMethod = s.lastBrewLogMethod,
            bagOf = ::bagOf,
            grinder = s.ownActiveGrinder(),
        )
    }

    /** A library bag: its saved grind for the active grinder is the log form's grind fallback. */
    private fun bagOf(beanId: String): coffee.crema.core.Bean? =
        uiState().beans.firstOrNull { it.id == beanId }

    fun updateLogBrew(transform: (coffee.crema.ui.brewlog.BrewLogDraft) -> coffee.crema.ui.brewlog.BrewLogDraft) {
        _logBrew.update { it?.let(transform) }
    }

    /** A method chip: re-template the draft's seeds for [method]. */
    fun reseedLogBrew(method: String) {
        val history = historyRows()
        _logBrew.update { it?.let { d -> coffee.crema.ui.brewlog.BrewLogSeeds.reseed(d, history, method, ::bagOf, effectiveState().ownActiveGrinder()) } }
    }

    fun closeLogBrew() {
        _logBrew.value = null
    }

    /**
     * Validate + save the draft as a manual brew (bag debit included) and
     * close the form. Returns false — the draft stays open, flagged
     * `attempted` — when the method name or a debit-able dose is missing, or
     * the date is refused.
     */
    fun saveLogBrew(nowMs: Long = System.currentTimeMillis()): Boolean {
        val d = _logBrew.value ?: return false
        val flagged = d.copy(attempted = true)
        val bean = d.beanId?.let { id -> uiState().beans.firstOrNull { it.id == id } }
        // Never persist an empty method (blank → null → not saved); the
        // presets are already normalized ids.
        val storedMethod = coffee.crema.core.normalizeBrewMethod(if (d.isCustom) d.customMethod else d.method)
        if (storedMethod == null || d.doseMissing(bean != null) || d.dateError(historyRows(), nowMs, coffee.crema.history.HistoryStore.capFor(uiState().historyHealth)) != null) {
            _logBrew.value = flagged
            return false
        }
        // A custom method's label rides on the row, so the brew keeps its
        // name if the method is later deleted (or lost on another device).
        val customLabel = if (coffee.crema.brew.isCustomMethodId(storedMethod)) {
            coffee.crema.brew.CustomMethods.find(storedMethod)?.label
        } else {
            null
        }
        val saved = addManualBrew(
            LibraryController.ManualBrewInput(
                method = storedMethod,
                methodLabel = customLabel,
                completedAtMs = d.completedAtMs ?: nowMs,
                beanId = bean?.id,
                doseG = d.dose.toFloat().takeIf { it > 0f },
                waterG = if (!d.espresso) d.water.toFloat().takeIf { it > 0f } else null,
                yieldG = if (d.espresso) d.water.toFloat().takeIf { it > 0f } else null,
                // Stamped with the active grinder, the one the form's dial and
                // seeds use (REVIEW-FINAL S4); 0 is a grind. On a remote, only
                // a grinder this device's own library has, else none: the row
                // is this device's, and the hub's id may name nothing here
                // (follow-up 39).
                grind = d.grind,
                grinder = effectiveState().ownActiveGrinder(),
                brewTempC = d.temp.toFloat().takeIf { it > 0f },
                durationMs = coffee.crema.ui.brewlog.parseBrewDurationMs(d.timeStr),
                rating = d.rating.takeIf { it > 0 },
                notes = d.notes.ifBlank { null },
                nextPlan = d.nextPlan.ifBlank { null },
            ),
        )
        // "Other…" free text → a one-time offer to keep it as a method (not
        // when it already names a preset — the normalized id would match).
        if (d.isCustom && coffee.crema.brew.BREW_METHOD_PRESETS.none { it.id == storedMethod }) {
            updateUi {
                it.copy(brewLibrary = it.brewLibrary.copy(
                    saveMethodPrompt = coffee.crema.ui.brewlog.SaveMethodPrompt(saved.id, d.customMethod.trim(), storedMethod),
                ))
            }
        }
        // Remember the method so the next log opens on it (web parity).
        if (uiState().lastBrewLogMethod != storedMethod) {
            updateUi { it.copy(brewLibrary = it.brewLibrary.copy(lastBrewLogMethod = storedMethod)) }
            persistPrefs()
        }
        _logBrew.value = null
        return true
    }

    private companion object {
        const val DOC_NOT_SAVED = "That recipe couldn't be saved."
    }
}

/** The profiles a built-in drink's shot can use on this device now (#1488); the core picks between them. */
internal fun drinkProfiles(s: MainUiState): coffee.crema.core.DrinkProfiles {
    fun named(id: String?) = id?.let { s.profiles.firstOrNull { p -> p.id == it } }?.let { coffee.crema.core.DrinkProfile(it.id, it.name) }
    return coffee.crema.core.DrinkProfiles(bean = named(s.activeBag()?.linkedProfileId), brew = named(s.activeProfileId))
}
