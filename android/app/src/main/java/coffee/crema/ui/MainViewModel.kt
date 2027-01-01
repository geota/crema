package coffee.crema.ui

import coffee.crema.beans.grinderNamed
import coffee.crema.diag.logged
import coffee.crema.history.editedDose
import coffee.crema.history.isManualLog
import android.app.Application
import android.content.Intent
import android.os.SystemClock
import android.util.Log
import coffee.crema.ProcessScope
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import android.os.BatteryManager
import coffee.crema.core.Command
import coffee.crema.core.CoreOutput
import coffee.crema.core.CremaBridge
import coffee.crema.core.Event
import coffee.crema.core.MachineRequest
import coffee.crema.core.WaterSessionKind
import coffee.crema.core.MmrReg
import coffee.crema.core.MmrRegister
import coffee.crema.core.Bean
import coffee.crema.core.ScaleRole
import coffee.crema.core.WeightTileAct
import coffee.crema.drive.DriveAuthorizers
import coffee.crema.drive.DriveStore
import coffee.crema.drive.DriveSync
import coffee.crema.core.builtinCremaProfiles
import coffee.crema.core.cremaProfileToWire
import coffee.crema.core.CommonSettings
import coffee.crema.core.defaultIdleSleepMin
import coffee.crema.runCatchingCancellable
import coffee.crema.settings.resetCommon
import coffee.crema.settings.withDe1appImport
import coffee.crema.settings.reviewDe1appImport
import coffee.crema.settings.toCommonSettings
import androidx.core.content.FileProvider
import coffee.crema.beans.LibraryStore
import coffee.crema.brew.RecipeFileStore
import coffee.crema.history.HistoryStore
import coffee.crema.history.ShotRow
import coffee.crema.history.StoredShot
import coffee.crema.history.effectiveGrindSetting
import coffee.crema.profiles.CustomProfileStore
import coffee.crema.profiles.HiddenProfileStore
import coffee.crema.profiles.PinnedProfileStore
import coffee.crema.maintenance.MaintenanceStore
import coffee.crema.persist.KeptAside
import coffee.crema.persist.KeptAsideNotices
import coffee.crema.persist.RefusedStore
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.SaveFloor
import coffee.crema.persist.Stores
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.Setting
import coffee.crema.settings.setting
import coffee.crema.visualizer.VisualizerClient
import coffee.crema.visualizer.VisualizerStore
import coffee.crema.visualizer.VisualizerSync
import coffee.crema.settings.SettingsStore
import coffee.crema.settings.FlowCalibrationStore
import coffee.crema.settings.SawModelStore
import coffee.crema.ble.BleScanner
import coffee.crema.ble.BleSessionRecorder
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ble.De1Uuids
import coffee.crema.ble.proxy.DeviceInfo
import coffee.crema.machine.CommandOutcome
import coffee.crema.machine.RecipePick
import coffee.crema.machine.MachineActions
import coffee.crema.machine.MachineCommand
import coffee.crema.machine.MachineCommands
import coffee.crema.machine.QcField
import coffee.crema.core.ShotQualityReport
import coffee.crema.core.brewTempRange
import coffee.crema.core.preinfusionDial
import coffee.crema.profiles.CremaProfile
import coffee.crema.profiles.brewDefaultsJson
import coffee.crema.profiles.SegmentEdit
import java.io.File
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.distinctUntilChangedBy
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.getAndUpdate
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.Job
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import android.net.Uri
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import coffee.crema.decent.DecentClient
import coffee.crema.decent.DecentStore
import coffee.crema.decent.DecentSync
import coffee.crema.decent.UniffiDecentCore
import coffee.crema.decent.decentShotRecordJson
import coffee.crema.ui.components.QuickSavePrompt
import coffee.crema.ui.brewlog.brewStop


/**
 * Owns the [CremaBridge] and the [De1BleManager], parses the JSON `CoreOutput`
 * the bridge returns, and projects decoded [Event]s into [MainUiState].
 *
 * Carried over from the Phase-0 proof-of-concept: connection, core ownership,
 * and per-screen state are still folded into one class so the end-to-end path
 * is readable top to bottom. Splitting these into proper layers is future work.
 */
/** The least time between two grinder-driven snapshot pushes (§6.2: at most 2 Hz). */
private const val GRINDER_SNAPSHOT_MIN_MS = 500L

/** At most one read of the recipes a hub's remotes show (#859) per this long: a pour changes the run's view with every reading. */
private const val HUB_RECIPES_MIN_MS = 150L

/** While hot water pours, a hub's remotes get its amount this often: just over the second the core holds one for them. */
private const val HUB_WATER_MS = 1_100L

/** How often a running headless window checks its deadlines. */
private const val WINDOW_CHECK_MS = 15_000L

/** A backup being downloaded from Drive, in the cache directory, starts with this. */
private const val DRIVE_DOWNLOAD_PREFIX = "restore-drive-"

class MainViewModel @JvmOverloads constructor(
    app: Application,
    /** How the session owner started this session ([coffee.crema.SessionOwner]):
     *  for the activity, or headless (a wake with no screen, session-holder
     *  deep dive §7.2). Tests and the activity get [coffee.crema.SessionMode.Activity]. */
    private val startMode: coffee.crema.SessionMode = coffee.crema.SessionMode.Activity,
) : AndroidViewModel(app) {

    /** First of all: the process can outlive a ViewModel, and this one starts
     *  from defaults, so no store may take a save until it has loaded here. */
    private val saveSession = SafeFile.startSession()

    /** Local display photos and appearance; not part of the machine settings wire. */
    internal val saver by lazy { coffee.crema.saver.SaverController(app, viewModelScope, notice = ::notifyUser) }

    /**
     * UI-only startup work waiting for the first [setAppForeground]`(true)`:
     * a list while a headless session has not been in the foreground yet,
     * null once it has, and null from the start for an activity session, so
     * an app launch runs everything in place, in today's order (deep dive
     * §7.2). Main thread. See [afterFirstForeground].
     */
    private var awaitingForeground: MutableList<() -> Unit>? =
        if (startMode == coffee.crema.SessionMode.Headless) mutableListOf() else null

    /** Run [work] now, or at the first foreground of a headless session. */
    private fun afterFirstForeground(work: () -> Unit) {
        awaitingForeground?.add(work) ?: work()
    }

    /** True while a headless session has not been in the foreground yet. */
    private val headlessBeforeForeground: Boolean get() = awaitingForeground != null

    // See [coreJson]: lenient enums, and the core enums tagged `kind`.
    private val json = coreJson

    /** The Rust core, behind the UniFFI bridge. */
    private val bridge: CremaBridge = CremaBridge()

    /** Test seam: the core bridge, to look at core-held state (the flow-calibration ledger). */
    @get:androidx.annotation.VisibleForTesting
    internal val bridgeForTest: CremaBridge get() = bridge

    init {
        // Every wake or sleep the core admits is admitted again at the BLE
        // transport entry, so a write queued behind another never outlives
        // its intent (B1-4 review 2).
        bridge.setTransportAdmission(true)
        // One fixed fact of the build (#864): only a nightly may try the hot
        // water after a shot on a DE1 that hasn't passed its test.
        if (coffee.crema.BuildConfig.MAY_TRY_UNTESTED_WATER) bridge.setMayTryUntestedWater(true)
        // The schedule's occurrence latch kept from earlier runs: an
        // occurrence that fired never fires again (B1-4 review 3).
        runCatching { bridge.restoreScheduleLatch(coffee.crema.headless.WakeAlarms.latch(app)) }
    }

    /** Test seam: the foreground flags the start mode set, presence's and the
     *  keep-alive's, as seen now. */
    @get:androidx.annotation.VisibleForTesting
    internal val foregroundFlagsForTest: Pair<Boolean, Boolean>
        get() = presence.appInForeground to bgConnection.isForeground

    /** Test seam: UI-only startup still waits for the first foreground. */
    @get:androidx.annotation.VisibleForTesting
    internal val uiStartupWaitingForTest: Boolean get() = headlessBeforeForeground


    /**
     * The core lane ([CoreLane], review #28): every `CoreOutput` applies there,
     * and the heavy FFI calls run there. What each core event does is
     * registered on it by the controller that owns its state, while that
     * controller is built and before any output can apply. The writers reach
     * later fields ([ble], [scale]) only when invoked.
     */
    /** Debug-build fault injection for the hardware run (DESIGN.md §7);
     *  never drops anything in a shipped build ([coffee.crema.faults]). */
    internal val faults: coffee.crema.faults.FaultInjector = coffee.crema.faults.installedFaults { appendLog(it) }

    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    private val waterTrialFiles = Dispatchers.IO.limitedParallelism(1)

    /** A nightly's log of the hot water after a shot (#864); null in any other build. */
    internal val waterTrial: coffee.crema.diag.WaterTrialLog? =
        if (!coffee.crema.BuildConfig.MAY_TRY_UNTESTED_WATER) null
        else coffee.crema.diag.WaterTrialLog(
            java.io.File(app.filesDir, coffee.crema.diag.WaterTrialLog.DIR),
            about = { waterTrialAbout() },
            follows = {
                runCatching { json.decodeFromString(coffee.crema.core.RecipeRunView.serializer(), bridge.recipeRunViewJson()).waterFollow }.getOrNull()
            },
            inBackground = { write -> viewModelScope.launch(waterTrialFiles) { write() } },
        )

    /** The trial log's first lines: the build, the DE1 and the settings it ran with. */
    private fun waterTrialAbout(): String = with(_ui.value) {
        "Crema ${coffee.crema.BuildConfig.VERSION_NAME}\n" +
            "DE1 firmware ${de1Firmware ?: "unknown"}, starts: $startPolicy\n" +
            "Setting ${if (waterAfterShot) "on" else "off"}, delay ${waterFollow.trialDelayS?.let { "$it s" } ?: "as usual"}, " +
            "auto-tare ${if (autoTare) "on" else "off"}"
    }

    private val lane: CoreLane = CoreLane(
        scope = viewModelScope,
        json = json,
        log = { appendLog(it) },
        writeDe1 = { target, bytes, urgent, ackUploadId, beforeWrite, order ->
            de1WritesForTest?.invoke(target, bytes, urgent)
            waterTrial.logged(target.string, bytes) {
                de1TransportForTest?.invoke(beforeWrite)
                    ?: ble.writeCharacteristic(target, bytes, urgent = urgent, ackUploadId = ackUploadId, beforeWrite = beforeWrite, order = order)
            }
        },
        writeScale = { bytes ->
            waterTrial.logged("Scale", bytes) {
                scale.writeCommand(bytes)
                true
            }
        },
        writeGrinder = { bytes -> grinder.writeCommand(bytes) },
        mayWriteGrinderSettings = { _ui.value.mayWriteGrinderSettings() },
        grinderWriteWithheld = { bridge.grinderWriteWithheld() },
        writeDoseScale = { bytes -> doseScale.writeCommand(bytes) },
        readState = { ble.readState() },
        profileWriteFailed = { id -> bridge.profileWriteFailed(SystemClock.elapsedRealtime().toULong(), id) },
        mmrWriteResult = { data, ok -> bridge.onMmrWriteResult(data, ok) },
        shotSettingsWriteResult = { token, delivered ->
            if (delivered == null) bridge.shotSettingsWriteUnknown(token) else bridge.shotSettingsWriteResult(token, delivered)
        },
        // The link can know the DE1 pours before the core has read it, and a
        // report or a reading can still wait for the core.
        acceptRequest = { token ->
            val behind = ble.stateBehind || scale.inputBehind
            bridge.acceptRequest(token, SystemClock.elapsedRealtime().toULong(), latestDe1State(), behind)
        },
        faults = faults,
        outputSeen = waterTrial?.let { trial -> trial::saw },
        tellLost = { text, toRemotes ->
            notifyUser(text)
            if (toRemotes) proxy.broadcastEvent(text)
        },
        currentLinks = { OutputLinks(ble.currentLink(), scale.currentLink(), doseScale.currentLink(), grinder.currentLink()) },
        afterOutputApplied = {
            library.afterCoreOutputApplied()
            recipeRun.afterCoreOutput()
            readWaterPour()
        },
    )

    /** The core's view of the hot water now running, after each output (the lane). A pure read. */
    private fun readWaterPour() {
        val pours = _ui.value.machineStateName == coffee.crema.core.MachineState.HotWater
        if (!pours && _live.value.waterPour == null) return
        val pour = if (!pours) null else runCatching {
            coreJson.decodeFromString<coffee.crema.core.WaterPourView?>(bridge.waterPourViewJson())
        }.getOrElse { appendLog("Hot water unreadable: ${it.message}"); null }
        _live.update { it.copy(waterPour = pour) }
    }

    /** Every DE1 write the lane hands the BLE manager (target, bytes, the
     *  urgent Stop lane), for tests, on the lane's thread. */
    @androidx.annotation.VisibleForTesting
    @Volatile
    internal var de1WritesForTest: ((coffee.crema.core.WriteTarget, ByteArray, Boolean) -> Unit)? = null

    /** The DE1 state byte the link reported last, ahead of the core's. */
    private fun latestDe1State(): UByte? = ble.latestStateByte?.toUByte()

    /** A DE1 link for tests: takes each write instead of the BLE manager,
     *  running its transport-entry check as the manager does ([CoreLane]'s
     *  power admission); returns whether it was written. */
    @androidx.annotation.VisibleForTesting
    @Volatile
    internal var de1TransportForTest: (((() -> Boolean)?) -> Boolean)? = null

    private val _ui = UiStore(MainUiState())

    /** The high-rate readouts as they arrive: the store every reader and
     *  writer uses, on its own thread and in order ([live] is the screens'
     *  view of it). In memory only: nothing persisted reads it. */
    private val _live = MutableStateFlow(LiveTelemetry())

    /**
     * The machine's configuration ([MachineConfigController]): the config
     * commands' bodies, the core inputs that follow settings, the steam /
     * hot-water packet and the setters that reach the core. Built before
     * everything it or [session] reach: construction only stores these, and
     * the callbacks reach later members only when invoked.
     */
    private val machineConfig: MachineConfigController = MachineConfigController(
        lane = lane,
        bridge = bridge,
        json = json,
        uiState = { _ui.value },
        updateUi = { transform -> _ui.update(transform) },
        editLibraryState = { transform -> _ui.edit({ it }, transform) },
        effectiveState = { effectiveState() },
        appendLog = { appendLog(it) },
        refusesOwnEdit = { refusesOwnEdit(it) },
        persistPrefs = { persistPrefs() },
        pushConfig = { proxy.pushConfig() },
        profileJson = { library.profileJson(it) },
        persistLibrary = { library.persistLibrary() },
        onBagSelected = { id, before, relayed -> library.onBagSelected(id, before, relayed) },
        onGrinderSelected = { library.onGrinderSelected(it) },
        pushStopTargets = { state -> session.pushStopTargets(state) },
        refreshStopTargetProjection = { session.refreshStopTargetProjection() },
        pushStartSettings = { session.pushStartSettings() },
        configureIdleSleep = { presence.configureIdleSleep(it) },
        pushSchedule = { presence.pushSchedule() },
        adjustCup = { changes -> session.adjustCup(changes) },
        resetCup = { session.resetCup() },
        clearCupValue = { field -> session.setCupValue(field, null) },
        mayFollowWater = { !headlessBeforeForeground },
    )

    /**
     * The machine session ([MachineSessionController]): its event handlers,
     * the service-mode clock, the shot record's markers, the shot start, the
     * desired profile, the stop targets and the connect setup. Built right after the lane, so its handlers come first for the
     * events another owner also handles (as when they were the VM's own); its
     * callbacks reach later members only when invoked.
     */
    private val session: MachineSessionController = MachineSessionController(
        lane = lane,
        waterFollowChanged = { readWaterFollow() },
        app = app,
        scope = viewModelScope,
        uiState = { _ui.value },
        updateUi = { transform -> _ui.update(transform) },
        updateLive = { transform -> _live.update(transform) },
        effectiveState = { effectiveState() },
        appendLog = { appendLog(it) },
        notify = { notifyUser(it) },
        tellRemotes = { proxy.broadcastEvent(it) },
        onMachineState = { prev, state, mode -> presence.onMachineState(prev, state, mode) },
        setLinkPriority = { high ->
            // The shot window: the dose scale and the grinder wait to connect
            // while it runs (LinkScheduler).
            proxy.transport.setShotActive(high)
            ble.setConnectionPriority(high = high)
        },
        captureCompletedShot = { durationMs, yieldG, peakPressure, peakTemp, completedAtMs, id, disposition, peakWeightG, sampleCount, recipeCapture, atStart ->
            library.captureCompletedShot(durationMs, yieldG, peakPressure, peakTemp, completedAtMs, id, disposition, peakWeightG = peakWeightG,
                sampleCount = sampleCount, recipeCapture = recipeCapture, atStart = atStart)
        },
        saveShotCapture = { id, jsonl, atStart, toMs -> library.saveShotCapture(id, jsonl, atStart, toMs) },
        setHotWaterTarget = { machineConfig.setHotWaterTarget(it) },
        pushConfig = { proxy.pushConfig() },
        pushConfigIfChanged = { proxy.pushConfigIfChanged() },
        recordFirstStepGuard = { on, at -> bleRecorder.recordFirstStepGuard(on, at) },
        armWake = { wake.arm(it) },
        scaleRemembered = { connection.state.value.rememberedScaleAddress != null },
        kickScaleReconnect = { connection.kickScaleReconnect() },
        bridge = bridge,
        json = json,
        profileJson = { library.profileJson(it) },
        startProfiles = { recipeRun.startProfiles()?.toString() },
        refreshHotWaterTarget = { machineConfig.refreshHotWaterTarget() },
        markAppSleepRequest = { presence.markAppSleepRequest() },
        firmwareHolds = { firmwareHolds() },
        markSetupDone = { firmwareCtl.setupDone = true },
        de1Ready = { ble.state.value == De1BleManager.State.READY },
        de1Address = { ble.connectedAddress },
        writeDe1 = { target, bytes -> ble.writeCharacteristic(target, bytes) },
        currentDe1Link = { ble.currentLink() },
        persistWarmupModel = {
            val blob = bridge.warmupModelJson()
            viewModelScope.launch {
                runCatching { warmupModelStore.save(blob) }
                    .onFailure { appendLog("Warm-up model save failed: ${it.message}") }
            }
        },
        recipeToSave = { done -> recipeRun.recipeToSave(done) },
        recipeCup = { recipeRun.cupValues() },
        persistCup = {
            val blob = bridge.cupJson()
            viewModelScope.launch {
                runCatching { cupStore.save(blob) }
                    .onFailure { appendLog("This cup's save failed: ${it.message}") }
            }
        },
        postReadyNotification = { ReadyNotifier.post(app) },
        fireWebhook = { type, payload -> webhooks.fire(type, payload) },
        uploadedProfile = {
            val s = effectiveState()
            val p = s.profiles.firstOrNull { it.id == s.activeProfileId }
            Triple(p?.id, p?.dose, p?.yieldOut)
        },
        storeSelection = { adoptStored(it) },
    )

    /** Whether this device sends webhooks: it holds the DE1 (not a remote, not a replay). */
    internal fun webhooksSendHere(): Boolean = _ui.value.let { it.mirror == null && !it.multiDevice.replayPrimary }

    /** Outgoing webhooks (#661): the core's rules; only the device holding the DE1 sends. */
    private val webhooks: coffee.crema.net.WebhookSender by lazy {
        coffee.crema.net.WebhookSender(
            scope = viewModelScope,
            settings = { effectiveState().webhooks },
            sends = { webhooksSendHere() },
            log = { appendLog(it) },
            json = json,
        )
    }

    /** MQTT's own thread: the link, its timers and the controller run one at a time here. */
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    private val mqttDispatcher = Dispatchers.Default.limitedParallelism(1)

    /**
     * MQTT to the user's own broker (#827): publishes the DE1 and takes the
     * hub's commands (behind the switch, off by default). It runs in this
     * session, so in a headless window too. The password stays in the shell.
     */
    internal val mqtt: coffee.crema.mqtt.MqttController by lazy {
        coffee.crema.mqtt.MqttController(
            scope = viewModelScope,
            dispatcher = mqttDispatcher,
            port = mqttPort,
            power = coffee.crema.mqtt.MqttPower(
                core = coffee.crema.mqtt.MqttPowerBridge(bridge) { appendLog(it) },
                deliver = { output, guard, written -> lane.deliver(output, guard, written) },
                apply = { output -> lane.deliver(output) },
                latestState = { ble.latestStateByte },
                now = { android.os.SystemClock.elapsedRealtime() },
                sleepAccepted = { presence.markAppSleepRequest() },
            ),
            settingsStore = coffee.crema.mqtt.MqttSettingsStore(getApplication(), json),
            secretStore = coffee.crema.mqtt.MqttCredentialStore(getApplication(), json),
            connector = coffee.crema.mqtt.MqttConnectors.default,
        )
    }

    /** The Home automation page's setup sheet (#827). */
    internal val mqttSetup: coffee.crema.mqtt.MqttSetup by lazy {
        val finder = coffee.crema.mqtt.MqttFinder(getApplication<Application>())
        coffee.crema.mqtt.MqttSetup(viewModelScope, mqtt, finder::search)
    }

    /** Open it once Crema may use the local network, which the search and the broker both need. */
    internal fun openMqttSetup(step: coffee.crema.mqtt.MqttSetupStep = coffee.crema.mqtt.MqttSetupStep.Find, tls: Boolean? = null) =
        localNetwork.withAccess { mqttSetup.open(step, tls) }

    /** The broker password on the clipboard: marked sensitive, and gone after a minute. */
    internal fun copyBrokerPassword(password: String) = secretClipboard.copy(password)

    /** Crema is in front again: a copied password past its minute goes now. */
    internal fun clearCopiedPassword() = secretClipboard.onFront()
    private val secretClipboard by lazy { coffee.crema.mqtt.SecretClipboard(getApplication<Application>(), viewModelScope) }

    /** What MQTT reads from this session. */
    internal val mqttPort: coffee.crema.mqtt.MqttSessionPort = object : coffee.crema.mqtt.MqttSessionPort {
        override fun holdsDe1() = webhooksSendHere()

        override fun machineId(): String? {
            val st = _ui.value
            if (st.bleState != De1BleManager.State.READY) return null
            // Not read yet: wait, so the id doesn't change once it is.
            if (MmrRegister.SerialNumber !in st.de1MachineInfo) return null
            val serial = st.de1MachineInfo[MmrRegister.SerialNumber]?.takeIf { it != 0u }?.toString()
            val request = coffee.crema.core.MqttMachineIdRequest(serial = serial, bleAddress = ble.connectedAddress)
            return runCatching {
                json.decodeFromString<String?>(
                    coffee.crema.core.mqttMachineIdJson(json.encodeToString(coffee.crema.core.MqttMachineIdRequest.serializer(), request)),
                )
            }.getOrNull()
        }

        override fun lastShot(): coffee.crema.mqtt.MqttRecordedShot? =
            _ui.value.lastShot?.takeIf { it.id != null && it.completedAtMs > 0 }?.let {
                coffee.crema.mqtt.MqttRecordedShot(
                    completedAtMs = it.completedAtMs,
                    shot = coffee.crema.core.MqttLastShot(
                        yieldG = it.yieldG,
                        durationS = it.durationMs / 1000f,
                        endedAt = java.time.Instant.ofEpochMilli(it.completedAtMs).toString(),
                    ),
                )
            }

        override fun inputs(nowMs: Long, bound: Boolean, lastShot: coffee.crema.core.MqttLastShot?): coffee.crema.core.MqttInputs {
            val st = _ui.value
            val live = _live.value
            val connected = bound && st.bleState == De1BleManager.State.READY
            val mm = live.waterLevelMm
            val fw = firmware.ui.value
            return coffee.crema.mqtt.mqttInputs(
                coffee.crema.mqtt.MqttFacts(
                    nowMs = nowMs,
                    connected = connected,
                    state = st.machineStateName,
                    substate = st.machineSubstate,
                    firmwareUpdate = fw.running || fw.holdsLink,
                    groupC = live.headTemp,
                    steamC = live.steamTemp,
                    tankMm = mm,
                    tankMl = mm?.let { coffee.crema.core.waterTankMl(it).toFloat() },
                    tankPct = mm?.let { coffee.crema.core.waterTankPercent(it).toFloat() },
                    timeToReady = st.timeToReady,
                    profile = st.profiles.firstOrNull { it.id == st.activeProfileId }?.name,
                    bean = st.activeBeanId?.let { id -> st.beans.firstOrNull { it.id == id }?.name },
                    recipe = recipeStatus(),
                    scaleConnected = st.scaleState == ScaleBleManager.State.READY,
                    lastShot = lastShot,
                    descaleDue = st.maintenanceReadout?.let { !it.descaleOk },
                    filterDue = st.maintenanceReadout?.let { !it.filterOk },
                    machineError = st.machineError,
                    elapsedS = live.shotElapsedMs / 1000f,
                    pressure = live.pressure,
                    flow = live.flow,
                    weight = live.scaleWeightG,
                ),
            )
        }

        override fun machine(): coffee.crema.core.MqttMachine {
            val st = _ui.value
            val model = coffee.crema.decent.decentModelName(st.de1MachineInfo[MmrRegister.MachineModel])
            return coffee.crema.core.MqttMachine(
                variant = model?.takeIf { it.startsWith("DE1") }?.removePrefix("DE1")?.trim()?.takeIf { it.isNotEmpty() },
                firmware = st.de1Firmware,
                cremaVersion = coffee.crema.BuildConfig.VERSION_NAME,
            )
        }

        override fun menus() = coffee.crema.core.MqttMenus(
            // A hidden built-in keeps its pin, but isn't offered.
            profiles = _ui.value.let { st -> st.profiles.filter { it.pinned && it.id !in st.hiddenProfileIds } }
                .map { coffee.crema.core.MqttPinned(it.id, it.name, custom = it.source == "custom") },
            recipes = if (_ui.value.runsRecipes) hubMenu() else emptyList(),
        )

        // Asked and made in one main-thread turn, as every pick is (X69).
        override suspend fun pickProfile(id: String, authorized: () -> Boolean): String? = withContext(Dispatchers.Main.immediate) {
            if (!authorized()) return@withContext coffee.crema.mqtt.mqttLink.commandsOff
            pickProfileForHub(id)
        }

        override suspend fun armRecipe(id: String, authorized: () -> Boolean): String? = withContext(Dispatchers.Main.immediate) {
            armRecipeForHub(id) { if (authorized()) null else coffee.crema.mqtt.mqttLink.commandsOff }
        }

        override fun log(line: String) = appendLog(line)
    }

    /** The recipe armed or in progress for MQTT, and the last one that closed; null when this device runs none. */
    private fun recipeStatus(): coffee.crema.core.RecipeStatus? {
        if (!_ui.value.runsRecipes) return null
        return runCatching { json.decodeFromString(coffee.crema.core.RecipeStatus.serializer(), bridge.recipeStatusJson()) }
            .getOrElse { appendLog("Recipe status failed: ${it.message}"); null }
    }

    /** The last menu read for a hub, by the library's rows: it is asked for every second. */
    private var hubMenu: Pair<List<kotlinx.serialization.json.JsonElement>, List<coffee.crema.core.MqttPinned>>? = null

    /** The favorite recipes that need the DE1, as a hub's menu lists them (the core's `recipe_menu`). */
    private fun hubMenu(): List<coffee.crema.core.MqttPinned> {
        val rows = guided.recipes.hubRecords()
        hubMenu?.takeIf { it.first === rows }?.let { return it.second }
        return runCatching { hubRecipeMenu(rows) }
            .getOrElse { appendLog("Recipes for the hub failed: ${it.message}"); emptyList() }
            .map { coffee.crema.core.MqttPinned(it.id, it.name, custom = !guided.recipes.isBuiltin(it.id)) }
            .also { hubMenu = rows to it }
    }

    /**
     * A hub's pick of recipe [id] (#865): null once it is armed and what Brew
     * shows, or why not. It goes the way a remote's pick does, as a headless
     * source, so the core can only arm it. [refusal] is asked in the turn of
     * the arm.
     */
    private suspend fun armRecipeForHub(id: String, refusal: () -> String?): String? {
        refusal()?.let { return it }
        if (!settings.loaded) return "Crema is starting up"
        if (firmware.ui.value.let { it.running || it.holdsLink }) return "The DE1 is updating its firmware"
        if (!_ui.value.runsRecipes) return "This device can’t run recipes now"
        val origin = coffee.crema.core.HeadlessSource.Mqtt
        var why: String? = null
        val armed = recipePicks.headlessPick(
            // Never by the cup on the scale: whoever picked isn't at it.
            arm = { now -> recipeRun.arm(id, startOnPour = false, headless = HeadlessArm(origin) { now(); refusal() }) { why = it } },
            select = {
                selectRecipe(id, guidedRecipe(id))
                // Sets no grinder: the core only drops what the pick before left waiting.
                grinderController.applyRecipeSettings(id, guided.recipeDocJson(id), coffee.crema.core.PickOrigin.Headless(origin))
            },
        )
        return if (armed) null else why ?: HUB_RECIPE_BUSY
    }

    /** A hub's pick of profile [id] (#1322): null once it is what Brew shows, or why not. */
    private fun pickProfileForHub(id: String): String? {
        if (!settings.loaded) return "Crema is starting up"
        if (firmware.ui.value.let { it.running || it.holdsLink }) return "The DE1 is updating its firmware"
        if (!library.hasProfile(id)) return "That profile is gone"
        val origin = coffee.crema.core.PickOrigin.Headless(coffee.crema.core.HeadlessSource.Mqtt)
        machineActions.leaveForProfilePick(id, origin)?.let { return it }
        val pick = MachineCommand.SetActiveProfile(id)
        machineActions.showConfig(pick)
        machineActions.commitConfig(pick, relayed = true)
        return null
    }

    /**
     * The UI state the screens collect: the effective projection of [_ui]
     * ([effective]: on a remote, the hub's mirrored values laid over this
     * device's own; elsewhere [_ui] itself). A telemetry sample does not
     * change it: the high-rate readouts are [live]'s (cohort review
     * 2026-10-25, P2-4).
     *
     * [_ui] holds this device's own values plus the mirror slice, and is what
     * the VM persists. VM code reads it directly for its own values and
     * [effectiveState] for what is on screen (spec §7.2).
     */
    val ui: StateFlow<MainUiState> = _ui.state
        .map { it.effective() }
        .stateIn(viewModelScope, SharingStarted.Eagerly, _ui.value.effective())

    /**
     * The readouts the screens collect, as low in the tree as they can
     * ([LiveReadouts]). While the screensaver covers everything nothing is
     * published, so the tree behind it stays still for hours on a wall tablet;
     * the saver going away publishes the latest at once. Logic reads the
     * store, never this: [_live]'s value is current on the caller's thread.
     */
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    val live: StateFlow<LiveTelemetry> = _ui.state
        .map { it.saverVisible }
        .distinctUntilChanged()
        .flatMapLatest { saverUp -> if (saverUp) emptyFlow() else _live }
        .stateIn(viewModelScope, SharingStarted.Eagerly, _live.value)

    /** This device's own state, for tests (AC-16): what [persistPrefs] saves. */
    @androidx.annotation.VisibleForTesting
    internal val ownState: StateFlow<MainUiState> = _ui.state

    /** The readouts as they arrive, for tests: [live] goes quiet behind the saver. */
    @androidx.annotation.VisibleForTesting
    internal val liveStore: StateFlow<LiveTelemetry> = _live

    /** Saver reads only the tank channel; the hidden Brew tree stays quiet. */
    internal val saverTankDepth = _live.map { it.waterLevelMm }.distinctUntilChanged()

    /** The state the screens show ([effective]). */
    private fun effectiveState(): MainUiState = _ui.value.effective()

    /**
     * Run [edit], the body of a read-only machine or session setter (§7.3),
     * unless this device is a remote: there it changes nothing — no own value,
     * no machine write — and says where to change it.
     */
    private inline fun editOwnSetting(setting: Setting, edit: () -> Unit) {
        if (refusesOwnEdit(setting)) return
        edit()
    }

    /** Whether [editOwnSetting] refuses [setting] here (a remote), saying so. */
    private fun refusesOwnEdit(setting: Setting): Boolean {
        if (_ui.value.mirror == null) return false
        appendLog("Not changing ${setting.name} on a remote")
        notifyUser("Change on ${_ui.value.remoteHubLabel()}")
        return true
    }



    /** App preferences: load, persist, restore, and the personal setters ([SettingsController]). */
    private val settings: SettingsController = SettingsController(
        store = SettingsStore(app, json),
        scope = viewModelScope,
        uiState = { _ui.value },
        updateUi = { transform -> _ui.update(transform) },
        isTablet = app.resources.configuration.smallestScreenWidthDp >= 600,
        connectionState = { connection.state.value },
        doseScaleState = { doseConnection.state.value },
        companionIdFor = { presence.companionIdFor(it) },
        pushConfig = { proxy.pushConfig() },
    )

    /** Learned SAW drip-model persistence — an opaque core-owned JSON blob. */
    private val sawModelStore = SawModelStore(app)
    private val flowCalibrationStore = FlowCalibrationStore(app)
    /** The learned warm-ups (#671): device-local, never in a backup. */
    private val warmupModelStore = coffee.crema.settings.WarmupModelStore(app)
    private val milkLeadStore = coffee.crema.settings.MilkLeadStore(app)
    private val steamCalibrationStore = coffee.crema.settings.SteamCalibrationStore(app)
    private val milkStopStore = coffee.crema.settings.MilkStopStore(app)
    /** This cup (#662), saved until it ends; device-local, never in a backup. */
    private val cupStore = coffee.crema.settings.CupStore(app)
    /** Water accumulation and the maintenance readouts ([MaintenanceController]). */
    private val maintenance: MaintenanceController = MaintenanceController(
        lane = lane,
        json = json,
        store = MaintenanceStore(app, json),
        scope = viewModelScope,
        uiState = { _ui.value },
        updateUi = { transform -> _ui.update(transform) },
        appendLog = { appendLog(it) },
    )

    /** Closed in [onCleared]; lives exactly as long as this ViewModel. */
    private val decentClient = DecentClient(json)

    /**
     * Decent account shot upload (#84) — sign-in + the per-shot push to
     * decentespresso.com's shot history. Same self-contained-controller shape
     * as [visualizer]; its [state] is mirrored into [MainUiState.decent] and
     * [sharing] drives it as an upload destination.
     */
    val decent: DecentSync = DecentSync(
        store = DecentStore(app, json),
        client = decentClient,
        scope = viewModelScope,
        buildRecord = { shot, machine, fullSamples ->
            decentShotRecordJson(
                core = UniffiDecentCore,
                json = json,
                shot = shot,
                machine = machine,
                appVersion = coffee.crema.BuildConfig.VERSION_NAME,
                fullSamples = fullSamples,
            )
        },
        shotViewUrl = { serial, id -> UniffiDecentCore.shotViewUrl(serial, id) },
        notify = { msg -> notifyUser(msg) },
        onShotUploaded = { localId, decentId, machine -> library.markShotDecentUploaded(localId, decentId, machine) },
        liveMachine = { sharing.liveMachine() },
        knownSerial = UniffiDecentCore::knownSerial,
        liveSerialUnreadable = { sharing.liveSerialUnreadable() },
        // The row as the store holds it, in view or not (#310 A3a); every upload reads its shot whole (P4a).
        currentShot = { id -> library.syncShot(id) },
        loadShot = { id -> library.loadShot(id) },
        onLinked = { sharing.offerCatchUp(UploadTargetId.Decent) },
    )

    /** Closed in [onCleared]; lives exactly as long as this ViewModel. */
    private val visualizerClient = VisualizerClient(json)

    /**
     * Visualizer sync — sign-in, account, shot upload. A self-contained
     * controller (deliberately NOT folded into this ViewModel); its [state]
     * is mirrored into [MainUiState.visualizer] below and the UI calls its
     * methods through this public handle.
     */
    val visualizer: VisualizerSync = VisualizerSync(
        store = VisualizerStore(app, json),
        client = visualizerClient,
        json = json,
        scope = viewModelScope,
        clientId = coffee.crema.BuildConfig.VISUALIZER_CLIENT_ID,
        appVersion = runCatching {
            app.packageManager.getPackageInfo(app.packageName, 0).versionName
        }.getOrNull() ?: "dev",
        notify = { msg -> notifyUser(msg) },
        onShotSynced = { localId, visualizerId -> library.markShotSynced(localId, visualizerId) },
        onPulledShots = { stubs -> library.insertPulledShots(stubs) },
        onApplyRemote = { localId, patch, pulled -> library.applyRemoteShot(localId, patch, pulled) },
        onAddRemoteTags = { localId, tags -> library.addRemoteTags(localId, tags) },
        onSignedIn = { sharing.offerCatchUp(UploadTargetId.Visualizer) },
        // What sync reads is the store's, never the view (#310 A3a): the row by id,
        // and every row for the pull's planners and the upload backlog.
        currentShot = { id -> library.syncShot(id) },
        loadShot = { id -> library.loadShot(id) },
        allShots = { library.syncRows() },
        viewShots = { library.syncRows() },
        hasSeries = { shot -> library.hasCurve(shot) },
        hasProfile = { id -> library.shotHasProfile(id) },
        historyCap = { library.historyCap },
        awaitRows = { library.awaitRows() },
        shotsLoaded = { library.rowsReady },
        historyRefused = { library.historyRefused },
        restoreRunning = { restoreState() == coffee.crema.restore.RestoreState.RUNNING },
        beanLibrary = { effectiveState().libraryFile() },
        editBeanLibrary = { edit -> library.editBeanLibrary(edit) },
        onBeansSynced = { library.persistLibrary() },
        networkWatcher = coffee.crema.visualizer.DefaultNetworkWatcher(app),
    )

    /**
     * Sharing coordination across the cloud destinations ([visualizer],
     * [decent]) — the capture-time fan-out + one notice per shot, the History
     * menu push, the "Upload N" backlog + catch-up offer, and the derived
     * [MainUiState.sharing]. See [SharingController].
     */
    val sharing: SharingController = SharingController(
        scope = viewModelScope,
        visualizer = visualizer,
        decent = decent,
        uiFlow = _ui.state,
        updateUi = { transform -> _ui.update(transform) },
        notify = { notifyUser(it) },
        syncRows = { library.syncRows() },
        syncRowsVersion = { library.syncRowsVersion },
        rowsSettled = { library.rowsReadyFlow },
    )

    /** Visualizer's auto-upload toggle; turning it on offers the backlog once. */
    fun setVisualizerAutoUpload(enabled: Boolean) = sharing.setAutoUpload(UploadTargetId.Visualizer, enabled)

    /** Decent's auto-upload toggle; turning it on offers the backlog once. */
    fun setDecentAutoUpload(enabled: Boolean) = sharing.setAutoUpload(UploadTargetId.Decent, enabled)

    fun runCatchUp() = sharing.runCatchUp()

    fun dismissCatchUp() = sharing.dismissCatchUp()

    /** Push the whole backlog to every enabled destination ("Upload N"). */
    fun uploadMissing() = sharing.uploadMissing()

    /** Push one shot to the chosen destinations (the menu picked them) — one notice for all. */
    fun uploadShotTo(shot: ShotRow, targets: List<UploadTarget>) = sharing.uploadShotTo(shot, targets)

    /**
     * Google Drive backup controller — a self-contained sibling of [visualizer].
     * Owns the Drive sign-in (the build's DriveAuthorizers) + token freshness + the upload/list/download calls; the
     * backup BYTES come from this VM via the callbacks (the same `crema-backup/v1`
     * JSONL the local SAF backup writes). [state] is mirrored into [MainUiState.drive].
     */
    val drive: DriveSync = DriveSync(
        store = DriveStore(app, json),
        json = json,
        scope = viewModelScope,
        clientId = coffee.crema.BuildConfig.GOOGLE_DRIVE_CLIENT_ID,
        notify = { msg -> notifyUser(msg) },
        log = { appendLog(it) },
        backupZip = { daily -> library.buildBackupZip(if (daily) BackupKind.DAILY else BackupKind.DRIVE) },
        quickMark = { library.backupMark() },
        backupFileName = { library.backupFileName() },
        applyRestore = { file, wipe, from ->
            startRestoreFile(file, from?.name?.ifBlank { null } ?: "your Google Drive backup", if (wipe) RestoreMode.WIPE else RestoreMode.MERGE, from, adopt = true)
        },
        authorizers = DriveAuthorizers.create(app, coffee.crema.BuildConfig.GOOGLE_DRIVE_CLIENT_ID, json),
        restoreDownloadFile = { newDriveDownload() },
        autoBackupBlocked = { autoBackupBlocked() },
        damageByStore = { damageByStore() },
        restoreRunning = { restoreState() == coffee.crema.restore.RestoreState.RUNNING },
        unmetered = {
            val cm = app.getSystemService(android.net.ConnectivityManager::class.java)
            cm != null && !cm.isActiveNetworkMetered
        },
    )

    /** Per store the counts can't see, the newest time it was kept aside as
     *  damaged. Drive pins its copy from before when one moves. */
    internal fun damageByStore(): Map<String, Long> =
        PRE_DAMAGE_STORES.mapNotNull { name ->
            coffee.crema.persist.SafeFile.keptAsideLatestMs(java.io.File(getApplication<Application>().filesDir, name))?.let { name to it }
        }.toMap()

    /** Why a daily backup mustn't run now, or null. */
    internal fun autoBackupBlocked(): String? {
        val unhealthy = Stores.unhealthy()
        return when {
            unhealthy.isNotEmpty() -> "your ${unhealthy.joinToString(" and ")} couldn't be read"
            restoreState() == coffee.crema.restore.RestoreState.RUNNING -> "a restore is running"
            restoreState() == coffee.crema.restore.RestoreState.LEFTOVER -> "a restore didn't finish"
            else -> null
        }
    }

    /**
     * The library controller (review #43) — profiles (built-in + custom +
     * editor), the bean library + roaster directory (+ bag photos), the shot
     * history (capture, edits, discard-undo), and import/export/backup/
     * restore. A self-contained sibling of [visualizer] / [drive] /
     * [ProxyController] / [ConnectionController]; it OWNS the library
     * persistence (five stores + the raw profile-JSON caches). The library
     * rows stay in [MainUiState] and the controller reads/writes them
     * SYNCHRONOUSLY through the uiState/updateUi callbacks — the functions
     * that read them back (the stop targets, the config snapshot, the shot start) read
     * those fields immediately after library mutations, so an async mirror
     * would introduce read-after-write races. Whole-app concerns cross as
     * callbacks below.
     */
    private val library: LibraryController = LibraryController(
        app = app,
        json = json,
        scope = viewModelScope,
        bridge = bridge,
        visualizer = visualizer,
        liveMachine = { sharing.liveMachine() },
        autoUploadShot = { shot -> sharing.autoUpload(shot) },
        clearRecipes = { guided.clearRecipes() },
        recipeRows = { guided.recipes.backupRows() },
        applyRestoredCustomMethods = { methods, wipe -> guided.applyRestoredCustomMethods(methods, wipe) },
        uiState = { _ui.value },
        uiStore = _ui,
        effectiveState = { effectiveState() },
        driveBusy = { drive.state.value.busy },
        restoreRunning = { restoreState() == coffee.crema.restore.RestoreState.RUNNING },
        updateUi = { transform -> _ui.update(transform) },
        applyRows = { rows, rest -> _ui.edit(rows, rest) },
        notify = { notifyUser(it) },
        tellRemotes = { proxy.broadcastEvent(it) },
        appendLog = { appendLog(it) },
        fireWebhook = { type, payload -> webhooks.fire(type, payload) },
        mqttShot = { mqtt.noteShot(it) },
        applyGrinderSettings = { target -> grinderController.applyBagSettings(target) },
        grinderSettingsFor = { id -> grinderController.liveSettingsFor(id) },
        currentPrefs = { currentPrefs() },
        mqtt = { mqtt },
        saver = { saver },
        persistSawModel = {
            runCatching { sawModelStore.save(bridge.sawModelJson()) }
                .onFailure { appendLog("SAW model save failed: ${it.message}") }
        },
        persistFlowCalibration = {
            runCatching { flowCalibrationStore.save(bridge.flowCalibrationJson()) }
                .onFailure { appendLog("Flow calibration save failed: ${it.message}") }
        },
        setActiveProfile = { setActiveProfile(it) },
        loadSaved = { id, load ->
            // A save of the profile Brew has already is an edit, not a pick.
            if (recipePicks.decides && id != effectiveState().activeProfileId) {
                recipePicks.tryPick(profileRequest(coffee.crema.core.PickTarget.Profile, id, coffee.crema.core.PickOrigin.SaveAsNew), profileName(id), load)
            } else {
                load()
                null
            }
        },
        pushActiveProfile = { session.pushStopTargets(effectiveState()) },
        cupSaved = { saved, wrote -> session.cupSaved(saved, wrote) },
        brewSave = object : BrewSaveCore {
            override suspend fun <T> inTurn(block: suspend () -> T): T = recipeRun.inTurn(block)
            override suspend fun read(done: Boolean): BrewSaveCup = session.cupToSave(done)
            override fun recipe(id: String): String? = guided.recipeDocJson(id)
            override fun putRecipe(doc: String): Boolean = guided.putRecipeDoc(doc)
            override suspend fun recipeSaved(doc: String, cup: kotlinx.serialization.json.JsonElement, undo: Boolean) =
                recipeRun.recipeSaved(doc, cup, undo)
            override fun copyRecipe(doc: String, name: String): String? = guided.saveRecipeCopy(doc, name)
            override fun pickCopy(id: String, name: String, from: String): String? {
                val make = {
                    // The copy has the dose now: leaving the built-in loses nothing.
                    session.brewDoseSavedAway(from)
                    selectRecipe(id, guidedRecipe(id))
                }
                return recipePicks.tryPick(recipeRequest(id, coffee.crema.core.PickOrigin.SaveAsNew), name, make)
            }
        },
        undoCupEnd = { restored -> if (_ui.value.mirror == null) session.undoCupEnd(restored) },
        onProfileCleared = {
            persistPrefs()
            session.pushStopTargets(effectiveState())
        },
        persistSelection = { persistPrefs() },
        onShotAnnotationsEdited = { id -> decent.scheduleReplaceAfterEdit(id) },
        setGrindDial = { v -> setGrindDial(v) },
        pushConfig = { proxy.pushConfig() },
        // A remote's Undo of its relayed bag pick (F6): each part back to the
        // hub as the command a pick sends. "No profile" and "no grind" have
        // no relay command, so those parts stay as the hub has them.
        relaySelectionUndo = { change, grinderName ->
            change.profileId?.value?.let { setActiveProfile(it) }
            change.grinderId?.let { to -> machine.execute(MachineCommand.SetActiveGrinder(to.value, to.value?.let { grinderName })) }
            change.grind?.value?.let { machine.execute(MachineCommand.SetGrind(it)) }
        },
        onShotGround = { grinderId, dose -> maintenance.recordShot(grinderId, dose) },
        onShotKept = { onShotKept(it) },
    )

    private val behind = BehindFeed(viewModelScope, json, bridge, library.behindReads, busy = { _ui.value.shotInProgress }, log = ::appendLog)

    /** The earlier shot behind the live graph, as the setting and the core say; null draws none. */
    val behindShot: StateFlow<coffee.crema.core.BehindShot?> = combine(
        behind.told,
        _ui.state.map { it.graphBehind to it.shotInProgress }.distinctUntilChanged(),
        _live.map { it.shotTelemetry.isNotEmpty() }.distinctUntilChanged(),
    ) { _, (setting, running), shown -> behind.drawn(setting, running || shown) }
        .flowOn(kotlinx.coroutines.Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.Eagerly, null)

    // ── Recipes, custom methods and the Brew Log ──────────────────────────
    // (issue #10) — see [GuidedBrewController]. Its drafts are re-exposed
    // below so the screens keep reading the VM.

    private val guided: GuidedBrewController = GuidedBrewController(
        app = app,
        scope = viewModelScope,
        uiFlow = _ui.state,
        effectiveState = { effectiveState() },
        updateUi = { transform -> _ui.update(transform) },
        persistPrefs = { persistPrefs() },
        addManualBrew = { library.addManualBrew(it) },
        retagBrewMethod = { id, method, label -> library.retagBrewMethod(id, method, label) },
        notify = { notifyUser(it) },
        log = { appendLog(it) },
        historyRows = { library.historyRows() },
    )

    init {
        guided.recipeScaleConnected = { role ->
            when (role) {
                coffee.crema.core.DeviceRole.CupScale -> _ui.value.scaleState == coffee.crema.ble.ScaleBleManager.State.READY
                coffee.crema.core.DeviceRole.DoseScale -> _ui.value.doseScale.link == coffee.crema.ble.ScaleBleManager.State.READY
                else -> false
            }
        }
    }

    /** The recipe editor's open draft (recipes-unified §6, R11). */
    val recipeDocEdit: kotlinx.coroutines.flow.StateFlow<coffee.crema.ui.recipes.RecipeDocDraft?> get() = guided.docEdits.state
    val recipeDocEdits: coffee.crema.ui.recipes.RecipeDocEdits get() = guided.docEdits

    /** Open recipe [id] in the recipe editor; false when it can't be read. */
    fun openRecipeDoc(owner: String, id: String): Boolean = guided.docEdits.open(owner, id)

    /** A new, blank recipe in the editor. */
    fun newRecipeDoc(owner: String): Boolean = guided.docEdits.openNew(owner)

    /** The drink [template] in the editor (#856): the bag's own profile for its shot, else Brew's. Only a drink with a shot needs one. */
    fun newRecipeFromTemplate(owner: String, template: coffee.crema.core.RecipeTemplateInfo): Boolean {
        val s = effectiveState()
        val profile = s.activeProfile() ?: s.profiles.firstOrNull()
        if (profile == null && coffee.crema.core.StepKindName.Shot.string in template.kinds) {
            notifyUser("Add a profile first: a drink needs one for its shot")
            return false
        }
        val ctx = coffee.crema.core.TemplateCtx(
            bagProfileLink = s.activeBag()?.linkedProfileId != null,
            currentProfile = profile?.let { coffee.crema.core.ShotProfile(id = it.id, name = it.name, beanProfile = false) },
        )
        return guided.docEdits.openTemplate(owner, template.slug, ctx)
    }

    /** Save the editor's recipe and close it. */
    fun saveRecipeDoc(): String? {
        val onBrew = guided.docEdits.state.value?.owner == coffee.crema.ui.recipes.RecipeDocOwner.BREW
        val id = guided.docEdits.save() ?: return null
        // Made on Brew (new, or a built-in's copy): it is what Brew brews next.
        if (onBrew && _ui.value.mirror == null && id != _ui.value.activeRecipeId) pickRecipe(id, origin = null)
        return id
    }

    private val _recipeShare = kotlinx.coroutines.flow.MutableStateFlow<coffee.crema.ui.recipes.RecipeSharing?>(null)

    /** The open share sheet (recipes-unified §7.3), or null. */
    val recipeShare: kotlinx.coroutines.flow.StateFlow<coffee.crema.ui.recipes.RecipeSharing?> = _recipeShare

    /** Open the share sheet on the editor's recipe. */
    fun shareRecipeDoc() = openRecipeShare(guided.docEdits.state.value?.doc as? kotlinx.serialization.json.JsonObject)

    /** Open the share sheet on the stored recipe (or built-in) [id]. */
    fun shareRecipe(id: String) = openRecipeShare(guided.docEdits.stored(id))

    private fun openRecipeShare(doc: kotlinx.serialization.json.JsonObject?) {
        val s = _ui.value
        _recipeShare.value = doc?.let {
            coffee.crema.ui.recipes.RecipeShare.formats({ f: String, j: String -> coffee.crema.core.recipeCall(f, j) }, it, library.customProfiles(), s.grinders, s.containers)
        }
        if (_recipeShare.value == null) notifyUser("Couldn’t share that recipe.")
    }

    fun closeRecipeShare() {
        _recipeShare.value = null
    }

    private val _recipeImport = kotlinx.coroutines.flow.MutableStateFlow<coffee.crema.ui.recipes.RecipeImportPreview?>(null)

    /** A recipe file read and waiting for the person's Import (recipes-unified §7.3). */
    val recipeImport: kotlinx.coroutines.flow.StateFlow<coffee.crema.ui.recipes.RecipeImportPreview?> = _recipeImport

    /** Read a recipe file (Crema's, a DSx2 favourite, a Decenza recipe) into a preview. */
    fun previewRecipeImport(uri: android.net.Uri) {
        viewModelScope.launch {
            val (name, text) = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                library.shownName(uri) to runCatching {
                    getApplication<Application>().contentResolver.openInputStream(uri)
                        ?.use { coffee.crema.ui.recipes.RecipeShare.readFile({ f: String, j: String -> coffee.crema.core.recipeCall(f, j) }, it) }
                }.getOrNull()
            }
            if (text.isNullOrBlank()) { notifyUser("Couldn’t read that file."); return@launch }
            val s = _ui.value
            // Every recipe here, one this build can't read included.
            val recipes = guided.recipeDetailRows().orEmpty()
            coffee.crema.ui.recipes.RecipeShare.preview(
                { f: String, j: String -> coffee.crema.core.recipeCall(f, j) }, text,
                recipeNames = recipes.filter { it.deletedAt == null }.mapNotNull { it.name },
                recipeIds = recipes.map { it.id },
                profilesJson = library.allProfiles(),
                coffees = coffee.crema.ui.recipes.openCoffees(s),
                grinders = s.liveGrinders,
                containers = s.containers.toList(),
                units = coffee.crema.core.ViewUnits(weight = s.weightUnit, temp = s.tempUnit),
                fileName = name.orEmpty(),
            )
                .onSuccess { _recipeImport.value = it }
                .onFailure { notifyUser("Couldn’t import that recipe — ${it.message}") }
        }
    }

    /** Answer the previewed row that asks about [key]: [id], or null for none of them. */
    fun chooseInRecipeImport(key: String, id: String?) {
        _recipeImport.value = _recipeImport.value?.let { it.copy(picks = it.picks + (key to id)) }
    }

    fun cancelRecipeImport() {
        _recipeImport.value = null
    }

    /** Import the previewed recipe: its new profiles, then the recipe; it shows in the Library. */
    fun applyRecipeImport() {
        val preview = _recipeImport.value?.takeIf { it.settled } ?: return
        _recipeImport.value = null
        viewModelScope.launch {
            val result = coffee.crema.ui.recipes.RecipeShare.apply(
                { f: String, j: String -> coffee.crema.core.recipeCall(f, j) }, preview,
                recipeId = coffee.crema.core.newRecipeId(),
                newProfileIds = List(preview.profileCount) { coffee.crema.core.newProfileId() },
                nowMs = System.currentTimeMillis(),
            ).getOrElse { notifyUser("Couldn’t import that recipe — ${it.message}"); return@launch }
            // Profiles first: a stored recipe never names a profile that isn't there yet.
            result.profiles.forEach { library.adoptCustomProfile(it) }
            // Import never loads (A32): the recipes are stored, nothing more.
            val stored = result.recipes.mapNotNull { doc -> guided.docEdits.store(doc) }
            notifyUser(
                when {
                    result.recipes.isEmpty() -> "Nothing to import in that file."
                    stored.size < result.recipes.size -> "Some of that file couldn’t be saved."
                    else -> "Imported “${preview.name}”."
                },
            )
        }
    }

    private val _saveAs = kotlinx.coroutines.flow.MutableStateFlow<coffee.crema.ui.recipes.SaveAsSheet?>(null)

    /** The open Includes sheet of a Save as recipe (recipes-unified §6.1). */
    val saveAsRecipe: kotlinx.coroutines.flow.StateFlow<coffee.crema.ui.recipes.SaveAsSheet?> = _saveAs

    /**
     * Save shot [id] as a recipe: its run's recipe when it was part of a run,
     * else the hand brew or the shot itself. Opens the Includes sheet, or with
     * one part only (a lone shot) the editor straight away, then [onOpened].
     */
    fun startSaveAsRecipe(owner: String, id: String, onOpened: () -> Unit = {}) {
        viewModelScope.launch {
            val shot = library.loadShotOrNull(id) ?: run { notifyUser("Couldn’t read that shot just now."); return@launch }
            val runId = coffee.crema.ui.recipes.runIdOf(shot.run)
            val source = when {
                runId != null -> {
                    val run = library.runJson(runId)?.let { runCatching { kotlinx.serialization.json.Json.parseToJsonElement(it) }.getOrNull() }
                        as? kotlinx.serialization.json.JsonObject
                        ?: run { notifyUser("Couldn’t read that run just now."); return@launch }
                    coffee.crema.ui.recipes.SaveAsSource.Run(run)
                }
                shot.brewMethod != null -> coffee.crema.ui.recipes.SaveAsSource.HandBrew(coffee.crema.visualizer.wireShotJson(shot, forBackup = true))
                else -> coffee.crema.ui.recipes.SaveAsSource.Shot(coffee.crema.visualizer.wireShotJson(shot, forBackup = true))
            }
            coffee.crema.ui.recipes.RecipeSaveAs.plan({ f: String, j: String -> coffee.crema.core.recipeCall(f, j) }, source)
                .onSuccess { plan ->
                    _saveAs.value = coffee.crema.ui.recipes.SaveAsSheet(owner, plan)
                    // One part only (a shot's Shot step): nothing to choose, straight to the editor.
                    if (plan.rows.size <= 1 && confirmSaveAsRecipe(plan.rows.map { true })) onOpened()
                }
                .onFailure { notifyUser(it.message ?: "Couldn’t save that as a recipe.") }
        }
    }

    /** "Update … from this" (recipes-unified §4.6, #863): its sheet and its Undo. */
    val recipeUpdates: coffee.crema.ui.recipes.RecipeUpdates get() = guided.docUpdates

    /** "Not part of a recipe" (§4.3, #1225): a shot out of its run, and its Undo. */
    val runTakeOut = coffee.crema.ui.recipes.RunTakeOut(
        scope = viewModelScope,
        takeOut = { library.takeOutOfRun(it) },
        putBack = { run, shot -> library.putBackInRun(run, shot) },
        notify = ::notifyUser,
        log = { appendLog(it) },
    )

    /** The name of the recipe [row]'s run can update; null when none was kept or read, or it is gone or a built-in. */
    suspend fun updatableRecipe(row: coffee.crema.history.ShotRow): String? = try {
        coffee.crema.ui.recipes.runIdOf(row.run)?.let { library.runJson(it) }?.let { recipeUpdates.nameOf(it) }
    } catch (e: kotlinx.coroutines.CancellationException) {
        throw e
    } catch (_: Exception) {
        null
    }

    /** [row]'s Recipe section (§4.6, #1218); null = not in a run, or the run can't be read. */
    suspend fun runSection(row: coffee.crema.history.ShotRow): coffee.crema.ui.recipes.RunSection? = try {
        val core = { f: String, j: String -> coffee.crema.core.recipeCall(f, j) }
        val units = coffee.crema.core.ViewUnits(weight = _ui.value.weightUnit, temp = _ui.value.tempUnit)
        val recipes = guided.recipeDetailRows()
        val runId = coffee.crema.ui.recipes.runIdOf(row.run)
        if (runId != null) {
            library.runJson(runId)?.let { run ->
                // A shot that can't be read leaves out only its own numbers.
                val shots = coffee.crema.ui.recipes.runShotIds(run).mapNotNull { id -> if (library.findShot(id) == null) null else coreShotRowOrNull(id) }
                coffee.crema.ui.recipes.RunSections.ofRun(core, row.id, run, shots, recipes, units)
            }
        } else if (!row.recipeName.isNullOrBlank()) {
            library.loadShotOrNull(row.id)?.let {
                coffee.crema.ui.recipes.RunSections.ofLegacy(core, row.id, coffee.crema.visualizer.wireShotJson(it, forBackup = true), recipes, units)
            }
        } else {
            null
        }
    } catch (e: kotlinx.coroutines.CancellationException) {
        throw e
    } catch (_: Exception) {
        null
    }

    /** What [rows] say about the recipes they came from (§4.6, #1224), by row id. */
    suspend fun runRows(rows: List<coffee.crema.history.ShotRow>): Map<String, coffee.crema.core.RunRowView> = try {
        val units = coffee.crema.core.ViewUnits(weight = _ui.value.weightUnit, temp = _ui.value.tempUnit)
        val recipes = guided.recipeDetailRows()
        val ids = rows.mapNotNull { coffee.crema.ui.recipes.runIdOf(it.run) }.distinct()
        val runs = if (ids.isEmpty()) emptyList() else library.runsJson(ids)
        kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
            coffee.crema.ui.recipes.RunRows.views({ f, j -> coffee.crema.core.recipeCall(f, j) }, rows, runs, recipes, units)
        }
    } catch (e: kotlinx.coroutines.CancellationException) {
        throw e
    } catch (_: Exception) {
        emptyMap()
    }

    private suspend fun coreShotRowOrNull(id: String): String? = try {
        library.coreShotRow(id)
    } catch (e: kotlinx.coroutines.CancellationException) {
        throw e
    } catch (_: Exception) {
        null
    }

    /** Whether Make again (§4.6) may pick recipe [id] now; says what to finish when not. Picks nothing. */
    fun mayMakeAgain(id: String): Boolean {
        // A remote's pick is the hub's to answer, never by a run held here.
        if (_ui.value.mirror != null) return true
        val refusal = recipePicks.refusal(recipeRequest(id, coffee.crema.core.PickOrigin.MakeAgain)) ?: return true
        notifyUser(refusal)
        return false
    }

    private fun recipeRequest(id: String, origin: coffee.crema.core.PickOrigin) =
        coffee.crema.core.PickRequest(target = coffee.crema.core.PickTarget.Recipe, id = id, origin = origin)

    /** This device's picks, through the core's gate (§3.4). */
    private val recipePicks: RecipePicks by lazy {
        RecipePicks(
            ask = bridge::pickJson,
            state = { _ui.value },
            run = recipeRun,
            restore = object : RecipePicks.Restore {
                override fun bag(id: String?) = selectBean(id)
                override fun profile(id: String) = setActiveProfile(id)
                override fun recipe(id: String?) = if (id == null) clearRecipe() else selectRecipe(id, guidedRecipe(id))
                override fun cup() = session.undoPickedCup()
            },
            show = { notice -> _ui.update { it.copy(recipePickUndo = notice) } },
            notify = { notifyUser(it) },
        )
    }

    /** Undo the pick [seq] that ended a recipe: the selection before it. */
    fun undoRecipePick(seq: Long) = recipePicks.undo(seq)

    /** The runner card's Undo on a recipe a hub armed. */
    fun undoHubRecipe() = recipePicks.undoHeadless()

    /** The pick [seq]'s message went without Undo. */
    fun consumeRecipePickUndo(seq: Long) = recipePicks.dropUndo(seq)

    /** Make again (§4.6): pick recipe [id] in Brew, whose Start arms and starts it. Whether it was picked. */
    fun makeAgain(id: String): Boolean = pickRecipe(id, coffee.crema.core.PickOrigin.MakeAgain)

    /** Open what row [id]'s run did differently from its recipe. Nothing is written here. */
    fun startRecipeUpdate(id: String) {
        viewModelScope.launch {
            val row = library.findShot(id) ?: return@launch
            runCatching {
                val run = coffee.crema.ui.recipes.runIdOf(row.run)?.let { library.runJson(it) } ?: error("Couldn’t read that run just now.")
                // A shot deleted since only leaves its own differences out.
                val shots = coffee.crema.ui.recipes.runShotIds(run).mapNotNull { library.coreShotRow(it) }
                recipeUpdates.open(run, shots, row.completedAtMs)
            }.onFailure {
                if (it is kotlinx.coroutines.CancellationException) throw it
                notifyUser(it.message ?: "Couldn’t read that run just now.")
            }
        }
    }

    fun cancelSaveAsRecipe() {
        _saveAs.value = null
    }

    /** Build the recipe from the ticked rows and open it, unsaved, in the editor. */
    fun confirmSaveAsRecipe(ticked: List<Boolean>): Boolean {
        val sheet = _saveAs.value ?: return false
        _saveAs.value = null
        val doc = coffee.crema.ui.recipes.RecipeSaveAs.build(
            { f: String, j: String -> coffee.crema.core.recipeCall(f, j) }, sheet.plan, ticked, coffee.crema.core.newRecipeId(), System.currentTimeMillis(),
        ).getOrElse { notifyUser(it.message ?: "Couldn’t save that as a recipe."); return false }
        return guided.docEdits.openUnsaved(sheet.owner, doc)
    }

    /** Edit recipe [id] in the recipe editor; a built-in opens as its editable copy. */
    fun editRecipeDoc(owner: String, id: String) {
        if (guided.isBuiltinDrink(id)) return duplicateStoredRecipeDoc(owner, id)
        val target = if (guided.isBuiltinRecipe(id)) duplicateBrewRecipe(id)?.id ?: return else id
        if (!guided.docEdits.open(owner, target)) notifyUser("That recipe can’t be opened here.")
    }

    /** A copy of the stored recipe document [id] (one only the editor shows), stored and opened in the editor. */
    fun duplicateStoredRecipeDoc(owner: String, id: String) {
        if (!guided.docEdits.duplicate(owner, id)) notifyUser("That recipe can’t be copied here.")
    }

    /** A built-in's editable copy (credited), opened in its place. */
    fun duplicateRecipeDoc(id: String) {
        val owner = guided.docEdits.state.value?.owner ?: coffee.crema.ui.recipes.RecipeDocOwner.PROFILES
        if (guided.isBuiltinDrink(id)) return duplicateStoredRecipeDoc(owner, id)
        val copy = duplicateBrewRecipe(id) ?: return
        guided.docEdits.open(owner, copy.id)
    }

    /**
     * The recipe runner (R12): the core's run view, the
     * actions, the readings and the holds. Recipes arm from the unified
     * store ([coffee.crema.brew.RecipeLibraryStore.docJson]).
     */
    internal val recipeRun: RecipeRunController = RecipeRunController(
        scope = viewModelScope,
        bridge = bridge,
        lane = lane,
        library = library,
        uiFlow = _ui.state,
        updateUi = { transform -> _ui.update(transform) },
        // The unified store's row as the core runs it (a built-in converted
        // by the core); null for a row this build can't read.
        recipeDocJson = { id -> guided.recipeDocJson(id) },
        recipeWeighsOn = ::recipeWeighsOn,
        scaleConnected = { role ->
            when (role) {
                coffee.crema.core.DeviceRole.CupScale -> _ui.value.scaleState == coffee.crema.ble.ScaleBleManager.State.READY
                coffee.crema.core.DeviceRole.DoseScale -> _ui.value.doseScale.link == coffee.crema.ble.ScaleBleManager.State.READY
                else -> false
            }
        },
        // RunHolds.keep_alive (session-holder §7.8): charging only, with a
        // timed wake lock.
        keepAlive = { active, until ->
            bgConnection.setBrewSessionActive(active)
            bgConnection.setBrewSessionLockUntil(until)
        },
        cue = { guided.playBrewCue(it) },
        notify = { notifyUser(it) },
        runChanged = {
            steamMilk.runChanged()
            // What Save would write to it too.
            session.refreshCup()
        },
        storedSteps = { guided.docEdits.previewSteps(it) },
        log = { appendLog(it) },
    ).also { run ->
        lane.on<coffee.crema.core.Event.ScaleReading> { e -> run.onReading(coffee.crema.core.DeviceRole.CupScale, e.content.weight, e.content.flow) }
        lane.on<coffee.crema.core.Event.DoseScaleReading> { e -> run.onReading(coffee.crema.core.DeviceRole.DoseScale, e.content.weight, e.content.flow) }
        // A cup change on an attributed run is checkpointed with the run.
        lane.on<coffee.crema.core.Event.CupChanged> { run.checkpointSoon() }
        lane.on<coffee.crema.core.Event.CupEnded> { run.checkpointSoon() }
        library.afterRecipeRound = { run.refresh() }
        guided.onLibraryChange = { session.refreshCup() }
    }

    /** Tests: the run's keep-alive leg and its wake-lock end. */
    @androidx.annotation.VisibleForTesting
    internal val brewKeepAliveForTest: Pair<Boolean, Long?> get() = bgConnection.brewSessionForTest

    /** Arm the selected recipe on the runner (the big button's first press). */
    /** Recipe [recipeId]'s steps, for the runner before it is armed (null: none to show). */
    fun recipePreviewSteps(recipeId: String): List<coffee.crema.core.StepView>? = guided.docEdits.previewSteps(recipeId)

    /** Recipe [recipeId] before it is armed, with this cup's dose (#861). */
    fun recipeReadyView(recipeId: String): coffee.crema.core.RecipeRunView? = recipeRun.readyView(recipeId)

    /** What the next shot of recipe [recipeId] would start with now, its own profile and cup; null for none. */
    fun recipeShotPreview(recipeId: String): RecipeShot? = recipeRun.shotPreview(recipeId)

    /** The profile the recipe's shot [of] runs, for its dial in Quick Controls; null on a remote, which has none of the hub's recipe. */
    fun recipeShotDial(of: CupShot): BrewDial? = if (_ui.value.mirror != null) null else recipeRun.shotDial(of.recipeId, of.view.stepId)

    /** The scale recipe [recipeId] weighs on (#877): the brew scale unless it chose the dose scale. */
    fun recipeWeighsOn(recipeId: String): coffee.crema.core.DeviceRole =
        guided.docEdits.preview(recipeId)?.weighOn ?: coffee.crema.core.DeviceRole.CupScale

    /** Whether recipe [recipeId] has a step the DE1 makes: the core's `needs`. */
    fun recipeNeedsDe1(recipeId: String): Boolean =
        guided.docEdits.preview(recipeId)?.needs.orEmpty().contains(coffee.crema.core.DeviceRole.De1)

    fun recipeArm(recipeId: String) {
        viewModelScope.launch { recipeRun.arm(recipeId) }
    }

    /** Close the recipe's Done card. */
    fun dismissRecipeDone() = recipeRun.dismissFinished()

    /** The History row a finished run [runId] wrote: its run-only row, else its first. */
    fun recipeRunRow(runId: String): coffee.crema.history.ShotRow? =
        library.historyRows().filter { row ->
            ((row.run as? kotlinx.serialization.json.JsonObject)?.get("runId") as? kotlinx.serialization.json.JsonPrimitive)?.content == runId
        }.let { rows -> rows.firstOrNull { it.runOnly } ?: rows.firstOrNull() }

    /** Which presses on Brew's recipe buttons count: the session's, whichever button stands there. */
    internal val pressGuard = coffee.crema.ui.brewlog.PressGuard()

    /** The person has done nothing else since now, and the same recipe is on Brew: what a press that waits is still good for. */
    private fun stillWanted(): () -> Boolean {
        val taps = pressGuard.taps
        val recipe = effectiveState().selectedRecipeId()
        return { pressGuard.taps == taps && effectiveState().selectedRecipeId() == recipe }
    }

    /** The Start or Next that waits for a change of this cup, and whether it is [stillWanted]. */
    private var heldStart: Pair<kotlinx.coroutines.Job, () -> Boolean>? = null

    /**
     * [go] with a Start or a Next: at once, or, with a change of this cup still
     * on its way to the core (a dose typed just before it), after that change.
     * One waits at a time, for [START_WAIT_MS] at most, and only while it is
     * [stillWanted]; else it does nothing and says so.
     */
    private fun afterCupChanges(go: suspend (wanted: () -> Boolean) -> Unit) {
        // The same button again while it waits.
        if (heldStart?.let { (job, wanted) -> job.isActive && wanted() } == true) return
        heldStart?.first?.cancel()
        heldStart = null
        if (!session.cupChangesWait) {
            viewModelScope.launch { go { true } }
            return
        }
        val wanted = stillWanted()
        val job = viewModelScope.launch(start = kotlinx.coroutines.CoroutineStart.LAZY) {
            val came = kotlinx.coroutines.withTimeoutOrNull(START_WAIT_MS) { session.cupChangesIn(); true } == true
            heldStart = null
            if (came && wanted()) go(wanted) else notifyUser(START_DROPPED)
        }
        heldStart = job to wanted
        job.start()
    }

    /** Stop: a Start or an editor that still waits is off. */
    private fun dropWaiting() {
        pressGuard.movedOn()
        heldStart?.first?.cancel()
        heldStart = null
        cupOpening?.cancel()
    }

    /** The foot's Start on recipe [recipeId] that isn't armed yet: arm it and start it, one tap. */
    fun recipeStart(recipeId: String) = afterCupChanges { wanted ->
        // The pickers' recent ones, and its method's default, follow what was made (as the web).
        if (recipeRun.armAndStart(recipeId, wanted)) guided.touchRecipe(recipeId)
    }

    /** Take [kind] on the run, on [stepId] or the step it lands on; with [pressed], only if the run is still there. */
    fun recipeAct(kind: coffee.crema.core.RunActionKind, stepId: String? = null, pressed: RunPress? = null) {
        // A dose typed just before it is the one it takes. Nothing else waits.
        if (kind == coffee.crema.core.RunActionKind.Start || kind == coffee.crema.core.RunActionKind.StartMachine || kind == coffee.crema.core.RunActionKind.Next) {
            val shown = pressed ?: recipeRun.press()
            return afterCupChanges { recipeRun.act(kind, stepId, shown) }
        }
        viewModelScope.launch { recipeRun.act(kind, stepId, pressed) }
    }

    /**
     * Take [kind] on the hub's run from this remote (#860), for the run and
     * step the button [pressed] showed. The hub's core decides; its run shows
     * what came of it, and a refusal is a message.
     */
    fun hubRecipeAct(kind: coffee.crema.core.RunActionKind, pressed: RunPress) {
        if (_ui.value.mirror?.recipeTapping != false) return
        val tappedMs = proxy.hubNowMs() ?: return notifyUser(coffee.crema.machine.RelayMachine.UNREACHABLE)
        val tap = hubTap(kind, pressed, tappedMs) ?: return
        val waiting = { on: Boolean -> _ui.update { it.copy(mirror = it.mirror?.copy(recipeTapping = on)) } }
        waiting(true)
        machine.execute(tap) { waiting(false) }
    }

    /**
     * Set the recipe's Steam step [cup] for this cup, here or on the hub; null
     * goes back to the recipe's (#1207). Never the own steam time
     * ([setQcSteamTime]). A remote shows it at once, until the hub's snapshot has it.
     */
    fun setSteamStep(cup: CupSteam, set: coffee.crema.core.RelaySteamStepSet?) {
        if (_ui.value.mirror == null) {
            viewModelScope.launch { recipeRun.setSteamStep(cup.runId, cup.step.stepId, set) }
            return
        }
        val tappedMs = proxy.hubNowMs() ?: return notifyUser(coffee.crema.machine.RelayMachine.UNREACHABLE)
        var gen = 0L
        _ui.update { s ->
            val (next, at) = s.mirror?.withSteamStep(cup.step.stepId, set) ?: return@update s
            gen = at
            s.copy(mirror = next)
        }
        val cmd = MachineCommand.SetSteamStep(cup.runId, cup.step.stepId, set, tappedMs.coerceAtLeast(0).toULong())
        machine.execute(cmd) { outcome ->
            _ui.update { it.copy(mirror = it.mirror?.steamStepSettled(gen, accepted = outcome is CommandOutcome.Accepted)) }
        }
    }

    /**
     * Type this cup's dose for the hand brew [of] a recipe (#1215), here or on
     * the hub; null goes back to the weighed one or the recipe's. [keepWater]:
     * only the line's button says it. The core's refusal is a message.
     */
    fun setBrewDose(of: BrewDose, g: Double?, keepWater: Boolean? = null) = setBrewDose(of, g, keepWater) {}

    private fun setBrewDose(of: BrewDose, g: Double?, keepWater: Boolean?, done: () -> Unit) {
        if (_ui.value.mirror == null) return session.setBrewDose(of.recipeId, g, keepWater, refused = ::notifyUser, done = done)
        val run = effectiveState().mirror?.recipes?.recipeRun?.takeIf { it.recipeId == of.recipeId } ?: return
        val runId = run.runId ?: return
        val tappedMs = proxy.hubNowMs() ?: return notifyUser(coffee.crema.machine.RelayMachine.UNREACHABLE)
        val set = g?.let { coffee.crema.core.RelayBrewDoseSet(Math.round(it * 10).toInt().coerceIn(0, 65_535).toUShort(), keepWater) }
        var gen = 0L
        _ui.update { s ->
            val (next, at) = s.mirror?.withBrewDose(runId, set) ?: return@update s
            gen = at
            s.copy(mirror = next)
        }
        val step = run.current ?: run.steps.firstOrNull()?.id ?: return
        machine.execute(MachineCommand.SetBrewDose(runId, step, set, tappedMs.coerceAtLeast(0).toULong())) { outcome ->
            _ui.update { it.copy(mirror = it.mirror?.brewDoseSettled(gen, accepted = outcome is CommandOutcome.Accepted)) }
        }
    }

    /**
     * Change the recipe's one shot [of] for this cup (#1494), here or on the
     * hub: its dose or its yield, or whether the yield follows the dose. It
     * takes effect at once and starts nothing. The core's refusal is a message.
     * On a remote it is for the run it was shown for, never the next one.
     */
    fun setRecipeShot(of: CupShot, set: coffee.crema.core.RelayShotStepSet) {
        if (_ui.value.mirror == null) return session.setRecipeShot(of.recipeId, of.view.stepId, set, refused = ::notifyUser)
        val runId = of.runId?.takeIf { it == effectiveState().brewRun()?.runId } ?: return notifyUser(RecipeRunController.MOVED_ON)
        val tappedMs = proxy.hubNowMs() ?: return notifyUser(coffee.crema.machine.RelayMachine.UNREACHABLE)
        var gen = 0L
        _ui.update { s ->
            val (next, at) = s.mirror?.withShotStep(runId, of.view.stepId, set) ?: return@update s
            gen = at
            s.copy(mirror = next)
        }
        machine.execute(MachineCommand.SetShotStep(runId, of.view.stepId, set, tappedMs.coerceAtLeast(0).toULong())) { outcome ->
            _ui.update { it.copy(mirror = it.mirror?.shotStepSettled(gen, accepted = outcome is CommandOutcome.Accepted)) }
        }
    }

    /** The yield of the recipe's shot [of] in [mode], g or 1:x: on a remote, worked out from what it shows. */
    fun setRecipeShotMode(of: CupShot, mode: coffee.crema.core.YieldMode) {
        if (_ui.value.mirror == null) return setCupYieldMode(mode)
        val ratio = (of.view.yieldTarget as? coffee.crema.core.YieldTarget.Ratio)?.value?.toDouble()
        if ((ratio != null) == (mode == coffee.crema.core.YieldMode.Ratio)) return
        val (r, g) = coffee.crema.ui.screens.switchEditorYield(ratio, of.view.doseG.toDouble(), of.view.yieldG.toDouble())
        val set = if (r != null) coffee.crema.core.RelayShotStepSet.Ratio(coffee.crema.ui.brewlog.cupUnits(r, 100))
        else coffee.crema.core.RelayShotStepSet.Yield(coffee.crema.ui.brewlog.cupUnits(g, 10))
        setRecipeShot(of, set)
    }

    /**
     * An editor of this cup's dose, yield or milk opened: hot water that would
     * start by itself (#864) waits for a Start now, here or on the hub. It
     * never starts anything. A remote says so only of a run that has such
     * water, and tells the person only when that water still comes.
     */
    fun recipeEditorOpened() {
        if (_ui.value.mirror == null) session.recipeEditorOpened() else viewModelScope.launch { holdHubWater() }
    }

    /** False, and a message, when the hub's water still comes by itself. */
    private suspend fun holdHubWater(): Boolean {
        val shown = effectiveState()
        val run = shown.brewRun()?.takeIf { it.waterFollow != null && shown.hubTakesTaps() } ?: return true
        val step = run.current ?: run.steps.firstOrNull()?.id ?: return true
        val tappedMs = proxy.hubNowMs()?.coerceAtLeast(0)?.toULong()
        val outcome = if (tappedMs == null) CommandOutcome.Refused(coffee.crema.machine.RelayMachine.UNREACHABLE)
        else proxy.askHub(MachineCommand.RecipeStep(run.runId ?: return true, step, coffee.crema.core.RelayRecipeStepAction.EDIT, tappedMs))
        val why = when (outcome) {
            is CommandOutcome.Refused -> outcome.reason
            is CommandOutcome.Unknown -> "No reply from ${shown.remoteHubLabel()}"
            else -> return true
        }
        when (effectiveState().brewRun()?.waterFollow?.kind) {
            coffee.crema.core.WaterFollowKind.Follows -> notifyUser("The hot water still follows the shot: $why")
            coffee.crema.core.WaterFollowKind.Countdown -> notifyUser("The hot water still comes. Tap Stop to stop it. $why")
            else -> return true
        }
        return false
    }

    private var cupOpening: kotlinx.coroutines.Job? = null

    /**
     * Open an editor over Brew (a step's sheet, the chip's list, Quick
     * Controls) with [open]. It would cover Stop: while water is to come by
     * itself it opens only once the run, here or the hub's, shows that is off,
     * on the same step and with the tap [stillWanted]. If the water still
     * comes it stays shut and says why.
     */
    fun openCupEditor(open: () -> Unit) {
        cupOpening?.cancel()
        // Also for TalkBack, whose tap no page sees.
        pressGuard.movedOn()
        val shown = effectiveState()
        val run = shown.brewRun()
        // A view-only remote can't call it off, nor stop it.
        if (!waterPromised(run) || shown.mirror != null && !shown.hubTakesTaps()) {
            recipeEditorOpened()
            return open()
        }
        val wanted = stillWanted()
        cupOpening = viewModelScope.launch {
            if (shown.mirror == null) session.recipeEditorOpened() else if (!holdHubWater()) return@launch
            val now = kotlinx.coroutines.withTimeoutOrNull(WATER_HOLD_MS) { ui.first { it.waterRuns() || !waterPromised(it.brewRun()) } }
            when {
                !wanted() -> Unit
                now == null -> notifyUser(if (waterCountingDown(effectiveState().brewRun())) "The hot water still comes. Tap Stop to stop it." else "The hot water still follows the shot.")
                now.waterRuns() -> notifyUser("The hot water has already started. Tap Stop to stop it.")
                now.brewRun()?.press != run?.press -> notifyUser(RecipeRunController.MOVED_ON)
                else -> open()
            }
        }
    }

    /** ↺ on the hand brew's typed dose, with Undo (the core's, on the device holding the machine). */
    fun resetBrewDose(item: coffee.crema.core.CupBrewItem) {
        val of = effectiveState().brewDose() ?: return
        setBrewDose(of, null, null) {
            // A remote has no Undo of the hub's cup.
            if (_ui.value.mirror == null) offerCupResetUndo("${item.label} ${item.value} reset", null)
        }
    }

    /** Quick Controls' Reset: this cup's changes, and the recipe's Steam step's (#1207). */
    fun resetQuickControls() {
        resetCup()
        effectiveState().cupSteam()?.takeIf { it.isSet && it.gate.editable }?.let { setSteamStep(it, null) }
    }

    /** "Don't count that shot": the offered shot leaves the run. */
    fun recipeDetach() {
        viewModelScope.launch { recipeRun.detach() }
    }

    /** The open Log-brew form's draft, or null (see [NavRestore.restoreRoute]). */
    val logBrew: StateFlow<coffee.crema.ui.brewlog.BrewLogDraft?> get() = guided.logBrew

    /** The add / edit method dialog's draft, or null. */
    val methodEdit: StateFlow<coffee.crema.ui.brewlog.MethodEditDraft?> get() = guided.methodEdit

    // ── Declared above every `init` block (cohort review 2026-10-25, P3-2) ──
    // Kotlin initialises properties and runs `init` blocks in source order, so
    // a property declared below an init is still null/0 while that init runs
    // (the July 2026 launch crash).

    /**
     * The 1 s core clock while the DE1 link is up or coming up (cohort review
     * 2026-10-28, #2 N1): the upload ack watchdog, the machine-model wait, the
     * re-upload repeat, the lost-scale watchdog and steam eco. The bridge call
     * and its output both run on the core lane, so a tick's events are never
     * stale against a start queued on the lane.
     */
    private val coreTicker by lazy {
        CoreTicker(viewModelScope) { coreTick() }
    }

    /** One tick. The wall clock goes with it: the core stamps a steam's end
     *  and a dose capture with it, and has no clock of its own. */
    @androidx.annotation.VisibleForTesting
    internal suspend fun coreTick() = kotlinx.coroutines.withContext(lane.dispatcher) {
        val now = SystemClock.elapsedRealtime().toULong()
        bridge.setWallClock(now, System.currentTimeMillis().toULong())
        val links = lane.currentLinks()
        lane.applyJson(bridge.onTick(now), links)
        refreshWeightChip()
    }

    /** The core's wake hint (`WakeAt`, F16): one one-shot tick on the core
     *  lane, replaced by each hint and kept through a link drop or the
     *  background (#706). */
    private val wake by lazy {
        WakeTimer(viewModelScope, { SystemClock.elapsedRealtime() }, { at ->
            kotlinx.coroutines.withContext(lane.dispatcher) {
                val links = lane.currentLinks()
                lane.applyJson(bridge.onTick(at.toULong()), links)
            }
        })
    }

    /** Test seam: a wake-up tick is pending. */
    @androidx.annotation.VisibleForTesting
    internal val wakePending: Boolean get() = wake.pending

    // Recipe library.
    fun duplicateBrewRecipe(id: String): coffee.crema.core.BrewRecipe? = guided.duplicateBrewRecipe(id)
    fun isBuiltinRecipe(id: String): Boolean = guided.isBuiltinRecipe(id)
    fun deleteBrewRecipe(id: String) = guided.deleteBrewRecipe(id)
    fun setBuiltinRecipeHidden(id: String, hidden: Boolean) = guided.setBuiltinRecipeHidden(id, hidden)
    fun toggleRecipeFavorite(id: String) = guided.toggleRecipeFavorite(id)
    /** The rank a new favorite takes: after the others. */
    fun nextRecipePinRank(): UInt = guided.recipes.nextPinRank()
    fun setDefaultBrewRecipe(recipe: coffee.crema.core.BrewRecipe) = guided.setDefaultBrewRecipe(recipe)
    fun defaultBrewRecipeFor(method: String): coffee.crema.core.BrewRecipe? = guided.defaultBrewRecipeFor(method)
    /** A recipe as the core runs it (unified JSON), or null (unknown, deleted, or opaque). */
    fun recipeDocJson(id: String): String? = guided.recipeDocJson(id)
    /** Hide the recipe migration notice everywhere it shows. */
    fun dismissRecipeMigrationNotice() = guided.dismissMigrationNotice()

    // Your own brewing methods.
    fun openNewMethod(target: String, label: String = "") = guided.openNewMethod(target, label)
    fun openEditMethod(id: String) = guided.openEditMethod(id)
    fun updateMethodEdit(transform: (coffee.crema.ui.brewlog.MethodEditDraft) -> coffee.crema.ui.brewlog.MethodEditDraft) =
        guided.updateMethodEdit(transform)
    fun setMethodEditStyle(style: coffee.crema.core.BrewMethodStyle) = guided.setMethodEditStyle(style)
    fun closeMethodEdit() = guided.closeMethodEdit()
    fun saveMethodEdit(): Boolean = guided.saveMethodEdit()
    fun deleteCustomMethod(id: String) = guided.deleteCustomMethod(id)
    fun acceptSaveMethodPrompt() = guided.acceptSaveMethodPrompt()
    fun dismissSaveMethodPrompt() = guided.dismissSaveMethodPrompt()

    /**
     * What this device does for each [MachineCommand]: the bodies behind the
     * verbs. [ProxyController]'s local machine runs them for this device's own
     * UI and for a secondary's relayed commands alike. Declared before [proxy],
     * which takes it; its members reach later fields only when invoked.
     */
    private val machineActions = object : MachineActions {
        override fun applyStartShot(tappedHere: Boolean): CommandOutcome = session.applyStartShot(tappedHere)
        override fun relayStartRefusal(tappedMs: ULong): String? =
            bridge.hubRelayStartRefusal(tappedMs, android.os.SystemClock.elapsedRealtime().coerceAtLeast(0).toULong())
        override fun applyMachineState(request: MachineRequest): String? {
            // A remote's Stop too.
            if (request == MachineCommand.Stop.request) dropWaiting()
            return session.applyMachineState(request)
        }
        override fun applyWake() = session.applyWake()
        override fun applyCancelMaintenance() = session.applyCancelMaintenance()
        override fun applyTareScale() = scaleController.applyTareScale()
        override fun applyTareDoseScale() = scaleController.applyTareDoseScale()
        override fun applyContainerPick(role: coffee.crema.core.ScaleRole, containerId: String?) = scaleController.applyContainerPick(role, containerId)
        override fun applyHotWaterDose(dose: coffee.crema.core.HotWaterDose) = machineConfig.applyHotWaterDose(dose)
        override fun showConfig(cmd: MachineCommand.Config) = machineConfig.showConfig(cmd)
        override fun commitConfig(cmd: MachineCommand.Config, relayed: Boolean) = machineConfig.commitConfig(cmd, relayed).also {
            // A peer's profile is what Brew shows here too, over a recipe (X69).
            if (relayed && cmd is MachineCommand.SetActiveProfile) leaveManualFor(cmd.id)
        }
        override fun hasProfile(id: String): Boolean = library.hasProfile(id)
        override fun hasBean(id: String): Boolean = _ui.value.beans.any { it.id == id }
        override fun liveGrinder(id: String): coffee.crema.core.Grinder? = _ui.value.liveGrinders.firstOrNull { it.id == id }
        // Owner decision 5: while this hub's grinder collar sets the grind, a
        // remote's grind dial is refused, not silently reverted.
        override fun grindFollowedBy(): String? = _ui.value.takeIf { it.grinderFollow.status.collarSetsGrind() }
            ?.let { s -> s.grinders.firstOrNull { it.id == s.grinderFollow.grinder_id }?.name ?: grinderModelName(s.connectedGrinder.model) }
        override fun remoteCupRefusal(): String? = session.remoteCupRefusal()
        override fun applyQuickSave(save: MachineCommand.QuickSave, done: (CommandOutcome) -> Unit) {
            viewModelScope.launch {
                done(
                    try {
                        library.quickSave(save.copyName, save.asNew, save.toProfile)
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        appendLog("Save failed: ${e.message}")
                        CommandOutcome.Refused("Save failed")
                    },
                )
            }
        }
        // Someone is using Crema on a mirror: that's presence at the machine.
        override fun notePeerActivity() = presence.idleActivity(coffee.crema.core.IdleActivity.Mirror)
        override fun configReady(): Boolean = settings.loaded
        // The core decides, and ends an armed recipe (X69); on a remote
        // a peer's pick asks the same verdict as a local load (#650).
        override fun leaveForProfilePick(id: String, origin: coffee.crema.core.PickOrigin): String? =
            if (recipePicks.decides) {
                recipePicks.refusalOrLeave(profileRequest(coffee.crema.core.PickTarget.Profile, id, origin))
            } else {
                _ui.value.profileLoadVerdict().takeUnless { it.load }?.message
            }
        override fun applyRecipePick(id: String, remote: String) = pickRecipeFor(id, remote)
        override fun applyRecipeTap(tap: MachineCommand.Control) = tapRecipeFor(tap)
    }

    /**
     * The multi-device proxy controller (review #43) — mode switching (normal /
     * hub / remote), the LAN relay + remote-link lifecycle, NSD peer
     * discovery and TOFU pairing. A self-contained sibling of
     * [visualizer] / [drive]; its [ProxyController.State] is mirrored into
     * [MainUiState] in `init`.
     *
     * It OWNS the app-wide BLE transport — the one Nordic-backed transport in
     * NORMAL mode, the relay tap or mirror link otherwise — behind a switchable
     * facade, so it MUST be constructed before the scanner and both BLE
     * managers below (they sit on [ProxyController.transport], and it closes
     * the Nordic `Environment` in [ProxyController.close]).
     *
     * Whole-app concerns stay in this VM, reached through the callbacks:
     * the machine command bodies ([machineActions]), the session-config snapshot/apply and the
     * TOFU paired-device list (persisted with the app prefs). The lambdas referencing
     * later-declared fields ([ble], [scale], [bleRecorder]) are only INVOKED
     * post-construction: the controller starts no role until `init` calls
     * [ProxyController.start] (the field-init-order trap, review #36).
     */
    private val proxy: ProxyController = ProxyController(
        app = app,
        json = json,
        scope = viewModelScope,
        setCoreReadOnly = { bridge.setReadOnly(it) },
        setFirstStepGuard = { bridge.setFirstStepGuard(it) },
        setRecorderEnabled = { bleRecorder.enabled = it },
        notify = { notifyUser(it) },
        appendLog = { appendLog(it) },
        connect = { connect() },
        disconnect = { disconnect() },
        disconnectDevices = {
            cancelPendingScalePairing()
            ble.disconnect(); connection.disconnectScale(); grinder.disconnect()
            thermometerController.onRoleSwitch()
            steamMilk.closeCalibration()
        },
        connectScale = { connectScale() },
        scaleAttachWanted = {
            scale.state.value.let { it != ScaleBleManager.State.READY && it != ScaleBleManager.State.SCANNING }
        },
        de1Connected = { ble.connectedAddress != null },
        machineStateName = { _ui.value.machineStateName?.string },
        machineActions = machineActions,
        snapshotConfig = { remoteConfig.configSnapshotJson() },
        applyConfig = { remoteConfig.applyRemoteConfig(it) },
        snapshotGrinder = { remoteConfig.grinderUpdateJson() },
        applyGrinder = { remoteConfig.applyRemoteGrinder(it) },
        snapshotDoseFollow = { remoteConfig.doseFollowUpdateJson() },
        applyDoseFollow = { remoteConfig.applyRemoteDoseFollow(it) },
        snapshotMilkProbe = { remoteConfig.milkProbeUpdateJson() },
        applyMilkProbe = { remoteConfig.applyRemoteMilkProbe(it) },
        snapshotVessels = { remoteConfig.vesselsUpdateJson() },
        applyVessels = { remoteConfig.applyRemoteVessels(it) },
        // The devices this primary holds: the DE1, plus the scale when one is
        // connected (issue 04) — its advertised name lets a secondary's scale
        // manager scan-match + re-derive the codec via connectScale.
        roster = {
            buildList {
                ble.connectedAddress?.let { add(hubDe1(it, ble.state.value)) }
                scale.connectedAddress?.let { addr ->
                    add(hubScale(addr, scale.connectedName, scale.state.value))
                }
            }
        },
        // Latest-value state/identity chars snapshot on attach; the COUNTED
        // streams — the DE1 ShotSample and the scale weight — stay live-only or
        // the mirror's core double-counts (issue 04; M1-PROTOCOL §5).
        isSnapshotChar = { _, char -> char != De1Uuids.SHOT_SAMPLE && char != scale.weightNotifyChar },
        // Remotes see grinder summaries, never its raw GATT (grinder-ble
        // §6.2), and the hub's view of the milk probe, never the thermometer's.
        isRelayedService = { it !in grinderController.serviceUuids && it !in thermometerController.serviceUuids },
        isRelayedDevice = { address ->
            !grinderController.isGrinderAddress(address) && !thermometerController.isThermometerAddress(address)
        },
        firmwareHoldsLink = { runCatching { bridge.firmwareLocksWrites() }.getOrDefault(false) },
        onRoleStarting = { role, refind ->
            cancelPendingScalePairing()
            coffee.crema.MachineNotices.revokeIfRoleChanged(app, role)
            remoteConfig.onRoleStarting(role, refind)
            // A remote holds no dose link (#665): dropped before the remote's
            // transport takes over.
            if (role == "secondary") doseConnection.setRemoteRole(true)
        },
        showPending = { remoteConfig.showPending(it) },
        hubShotOfRun = { effectiveState().hubShotOfRun() },
        onWelcomed = { hubName -> _ui.update { s -> s.copy(mirror = s.mirror?.welcomed(hubName)) } },
        onModeApplied = { role, host, port ->
            _ui.update {
                it.copy(
                    multiDevice = it.multiDevice.copy(
                        proxyRole = role,
                        // Keep the secondary target sticky across mode changes: only a
                        // `secondary` switch updates host/port. Otherwise stopping a mirror
                        // (→ normal) would wipe the debug/manual peer from the picker, so on
                        // a network with no NSD you couldn't re-mirror without re-seeding it.
                        proxyPrimaryHost = if (role == "secondary") host else it.multiDevice.proxyPrimaryHost,
                        proxyPrimaryPort = if (role == "secondary") port else it.multiDevice.proxyPrimaryPort,
                        // A new remote target's Welcome names its hub again.
                        mirroringPrimaryName = "",
                    ),
                )
            }
            persistPrefs()
            // A remote never holds the grinder link (the hub owns the grinder):
            // the core drops it, a hub or normal device takes it back.
            grinderController.syncCoreLink()
            // Nor the dose link: back off the remote role (its own transport
            // in place now), the remembered dose scale connects again.
            if (role != "secondary") doseConnection.setRemoteRole(false)
            thermometerController.onRoleApplied()
        },
        // The re-find reattached on a new port of the saved host: that is
        // the remote's target now (same role, same hub, nothing to drop).
        // Applied after the prefs load, which would otherwise put the old
        // target back (and persistPrefs does nothing before it).
        onTargetMoved = { host, port ->
            viewModelScope.launch {
                settings.ready.await()
                _ui.update { it.copy(multiDevice = it.multiDevice.copy(proxyPrimaryHost = host, proxyPrimaryPort = port)) }
                persistPrefs()
            }
        },
        prefsReady = { settings.ready.await() },
        // The Brew status card says why a start was refused (web parity);
        // the reason is logged, as a message would be.
        startRefused = { reason ->
            appendLog(reason)
            _ui.update { it.copy(shotStartError = reason, status = reason) }
        },
        localNetworkGranted = { hasLocalNetworkAccess() },
    )

    /** Local network access is allowed (API 37+; always true below). */
    private fun hasLocalNetworkAccess(): Boolean =
        localNetworkPermissions(android.os.Build.VERSION.SDK_INT).all {
            androidx.core.content.ContextCompat.checkSelfPermission(getApplication(), it) ==
                android.content.pm.PackageManager.PERMISSION_GRANTED
        }

    /**
     * Local network access (API 37+) for the hub and remotes: every LAN entry
     * point below runs through it ([LocalNetworkGate]). MainActivity shows the
     * system dialog while [localNetworkRequests] is true. Once allowed, NSD
     * starts browsing and advertising (held back until then).
     */
    private val localNetwork = LocalNetworkGate(
        isGranted = { hasLocalNetworkAccess() },
        publish = { access -> _ui.update { it.copy(multiDevice = it.multiDevice.copy(localNetwork = access)) } },
        notify = { notifyUser(it) },
        onGranted = { proxy.onLocalNetworkGranted() },
        // Headless, nobody can answer the dialog: never ask, run nothing.
        mayAsk = { !headlessBeforeForeground },
    )

    /**
     * The VM side of hub / remote config ([RemoteConfigController]): the hub's
     * config snapshot, a remote's mirror slice and its pending edits, and the
     * role switches with the T6 adoption. Built after [proxy], which it drives.
     */
    private val remoteConfig: RemoteConfigController = RemoteConfigController(
        proxy = proxy,
        json = json,
        scope = viewModelScope,
        uiState = { _ui.value },
        updateUi = { transform -> _ui.update(transform) },
        editLibraryState = { transform -> _ui.edit({ it }, transform) },
        effectiveState = { effectiveState() },
        appendLog = { appendLog(it) },
        notify = { notifyUser(it) },
        pushCoreInputs = { machineConfig.pushCoreInputs(it) },
        persistPrefsNow = { persistPrefsNow() },
        profileJson = { library.profileJson(it) },
        isBuiltinProfile = { library.isBuiltinProfile(it) },
        hasProfile = { library.hasProfile(it) },
        adoptCustomProfile = { library.adoptCustomProfile(it) },
        persistLibraryNow = { library.persistLibraryNow() },
        live = { _live.value },
        onPendingSettled = { session.refreshCupNow() },
        hubRetention = { flowCal.ui.value.retention },
        onHubRetention = { view ->
            runCatching { bridge.setHubRetentionJson(view?.let { json.encodeToString(coffee.crema.core.RetentionView.serializer(), it) }) }
                .onFailure { appendLog("Hub weight estimate model failed: ${it.message}") }
            flowCal.refresh()
        },
        firstStepGuard = { bridge.firstStepGuard() },
        onFirstStepGuard = { bridge.setFirstStepGuard(it) },
        hubRecipeFields = ::ownRecipeFields,
    )

    /**
     * The one app-wide BLE scanner, shared by both managers. A single
     * unfiltered scan dispatches each result by advertised-name match to
     * whichever device currently wants to connect — see [connect] / [connectScale].
     */
    private val bleScanner = BleScanner(
        transport = proxy.transport,
        onStatus = { line -> _ui.update { it.copy(status = line) } },
    )

    /**
     * The one session-wide BLE recorder, shared by both managers. A connection
     * counter inside it opens a single capture file when the first device (DE1
     * or scale) connects and closes it when the last disconnects, so a session
     * with both devices produces ONE interleaved file that replays through a
     * single `CremaCore` — important for scale-aware behaviour like shot-start
     * auto-tare.
     */
    private val bleRecorder = BleSessionRecorder(app).also { rec ->
        rec.sessionsKeepOf = { _ui.value.bleSessionsKeep }
        rec.pinnedShotTimes = { library.historyRows().filter { it.pinned }.map { it.completedAtMs } }
        rec.historySettled = { library.historySettled }
    }

    private val ble: De1BleManager = De1BleManager(
        transport = proxy.transport,
        bridge = bridge,
        recorder = bleRecorder,
        onCoreOutput = lane::deliver,
        onStatus = { line -> _ui.update { it.copy(status = line) } },
        timeline = coffee.crema.diag.ReconnectTimelines.recorder,
    )

    /** Keeps the process — and thus the DE1 link + its reconnect loop — alive
     *  while the screen is off (geota/crema#65). Gated on the user's pref AND
     *  charging by [BackgroundConnectionController]; fed the live DE1 state,
     *  effective setting, and foreground state below. */
    private val bgConnection = coffee.crema.ble.BackgroundConnectionController(
        app,
        foreground = startMode == coffee.crema.SessionMode.Activity,
    )

    /** When the keep-alive holds its wake lock (B1-wakelock, #822): fed the
     *  link and the machine's sleep state, read with the core's sleep time. */
    private val keepAliveLock = coffee.crema.ble.KeepAliveLock { android.os.SystemClock.elapsedRealtime() }

    /** Hand the keep-alive its current wake-lock end: on a link or machine
     *  state change, and as Crema goes to the background (the sleep time
     *  moves with use, which needs the screen), and after a wake's first
     *  idle-sleep tick. */
    private fun pushKeepAliveLock() {
        val due = runCatching { bridge.idleSleepDueMs()?.toLong() }.getOrNull()
        bgConnection.setKeepAliveLockUntil(keepAliveLock.until(due))
    }

    /**
     * Firmware updates (alpha, [FirmwareController]): the flash driver's scope,
     * its link surface and the Settings flow ([firmware]). Built after [ble],
     * which the flash drives; its callbacks reach later members only when
     * invoked.
     */
    private val firmwareCtl: FirmwareController = FirmwareController(
        app = app,
        json = json,
        bridge = bridge,
        ble = ble,
        scope = viewModelScope,
        uiState = { _ui.value },
        appendLog = { appendLog(it) },
        setFlashActive = { active ->
            if (active) cancelPendingScalePairing()
            bgConnection.setFirmwareFlashActive(active)
            // Scale Bluetooth stands down for the flash (Decenza 270b89df).
            connection.setFirmwareFlashActive(active)
            doseConnection.setFirmwareFlashActive(active)
            grinderController.onFirmwareFlash(active)
            thermometerController.onFirmwareFlash(active)
        },
        afterRelease = { session.afterFirmwareRelease() },
        restoreRunning = { restoreState() == coffee.crema.restore.RestoreState.RUNNING },
    )

    /** Settings → Machine → "Update firmware…" (alpha). */
    val firmware: coffee.crema.firmware.FirmwareUpdateController get() = firmwareCtl.update

    /**
     * A flash (or its erase / power-cycle window) holds the DE1 link: the
     * reconnect side-effects stay off the machine ([FirmwareController.holds]).
     */
    private fun firmwareHolds(): Boolean = firmwareCtl.holds()


    /**
     * The Bookoo scale connection. Shares the one [bridge] with [ble]: the core
     * is internally `Mutex`-guarded, so both managers feeding it concurrently
     * is safe. Its `CoreOutput` goes through the same [CoreLane.deliver] path.
     * It also shares the one [bleRecorder] so its weight notifications and
     * tare/timer writes land in the same interleaved capture file as the DE1's.
     */
    private val scale: ScaleBleManager = ScaleBleManager(
        transport = proxy.transport,
        bridge = bridge,
        recorder = bleRecorder,
        onCoreOutput = lane::deliver,
        // Also into the event log (and so Copy diagnostics), as the dose
        // scale's lines are: a connect that keeps failing must say why there.
        onStatus = { line ->
            _ui.update { it.copy(status = line) }
            appendLog("Scale: $line")
        },
        onScaleIdentified = { name, label -> scaleController.refreshScaleCapabilities(name, label) },
        timeline = coffee.crema.diag.ReconnectTimelines.recorder,
        faults = faults,
    )

    /** The dose scale's link (#665): a second [ScaleBleManager] feeding the
     *  core's dose slot, so the cup scale keeps the shot. */
    private val doseScale: ScaleBleManager = ScaleBleManager(
        transport = proxy.transport,
        bridge = bridge,
        recorder = bleRecorder,
        onCoreOutput = lane::deliver,
        onStatus = { line -> appendLog("Dose scale: $line") },
        onScaleIdentified = { _, label ->
            // A new link: what it has not said yet is unknown.
            _ui.update { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(model = label, settings = DoseScaleSettings()))) }
            refreshDoseScaleCapabilities()
        },
        timeline = coffee.crema.diag.ReconnectTimelines.recorder,
        faults = faults,
        slot = coffee.crema.ble.ScaleSlot.DOSE,
    )

    /** The dose scale's keep-alive cadence, ms, from its capabilities. */
    @Volatile private var doseScaleHeartbeatMs: Long? = null

    /** Read the dose scale's capabilities: its keep-alive cadence, the
     *  settings it has, and whether its buttons reach Crema (the Dose card's
     *  Buttons row). On connect, and when it says its firmware. */
    private fun refreshDoseScaleCapabilities() {
        val caps = runCatching {
            bridge.doseScaleCapabilities()?.let { json.decodeFromString(coffee.crema.core.ScaleCapabilities.serializer(), it) }
        }.getOrNull()
        doseScaleHeartbeatMs = caps?.heartbeat_interval_ms?.toLong()
        _ui.update { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(caps = caps))) }
    }

    /** The dose scale's link (#665): the same [ScaleRoleLink] as the cup
     *  scale's, with no link at all on a remote (the hub owns the scales). */
    private val doseConnection: ScaleRoleLink = ScaleRoleLink(
        scope = viewModelScope,
        coreDispatcher = lane.dispatcher,
        manager = doseScale,
        bleScanner = bleScanner,
        transport = proxy.transport,
        otherRoleAddresses = { listOf(scale.connectedAddress, connection.state.value.rememberedScaleAddress) },
        heartbeatIntervalMs = { doseScaleHeartbeatMs },
        sendHeartbeat = { lane.deliver(bridge.doseScaleHeartbeat()) },
        appendLog = { appendLog(it) },
        persistPrefs = { persistPrefs() },
        remotePolicy = ScaleRoleLink.RemotePolicy.NO_LINK,
        timeline = coffee.crema.diag.ReconnectTimelines.recorder,
    )

    private fun roleManager(role: ScaleRole) = if (role == ScaleRole.Cup) scale else doseScale

    private fun otherScaleAddresses(role: ScaleRole): List<String?> = if (role == ScaleRole.Cup) {
        listOf(doseScale.connectedAddress, doseConnection.state.value.rememberedAddress)
    } else {
        listOf(scale.connectedAddress, connection.state.value.rememberedScaleAddress)
    }

    private fun scaleChoiceAvailable(role: ScaleRole, address: String): Boolean {
        val manager = roleManager(role)
        // A role that is connected, connecting or reconnecting can be
        // replaced too: its link is dropped first ([prepareScaleChoice]).
        return scalePairingAllowed() &&
            !manager.connectedAddress.equals(address, ignoreCase = true) &&
            otherScaleAddresses(role).none { it?.equals(address, ignoreCase = true) == true }
    }

    /** The Scales sheet is open and shows the chooser inside its rows, so
     *  the pairing dialog stays closed (scale-page-redesign.md, answer 3). */
    internal val scalesSheetOpen = kotlinx.coroutines.flow.MutableStateFlow(false)

    internal val scalePairing = ScalePairing(
        scope = viewModelScope,
        transport = proxy.transport,
        available = ::scaleChoiceAvailable,
        unavailableReason = { role, address ->
            when {
                otherScaleAddresses(role).any { it?.equals(address, ignoreCase = true) == true } ->
                    if (role == ScaleRole.Cup) "Assigned to Dose scale" else "Assigned to Brew scale"
                roleManager(role).connectedAddress.equals(address, ignoreCase = true) -> "Already connected to this role"
                else -> null
            }
        },
        prepare = ::prepareScaleChoice,
        connect = ::connectScaleChoice,
        notifyUnavailable = { notifyUser("That scale is no longer available. Try again.") },
    )

    private suspend fun prepareScaleChoice(role: ScaleRole): Boolean {
        val manager = roleManager(role)
        if (!manager.canPair()) {
            // Replacing this role (connected, or a connect / reconnect under
            // way) leaves its remembered device untouched until the explicit
            // replacement reaches READY.
            when (role) {
                ScaleRole.Cup -> connection.disconnectScale()
                ScaleRole.Dose -> doseConnection.disconnect(forget = false)
            }
        }
        return manager.awaitRelease()
    }

    private fun connectScaleChoice(role: ScaleRole, match: coffee.crema.ble.BleTransport.ScanMatch): Boolean {
        if (!scaleChoiceAvailable(role, match.device.address) || !roleManager(role).canPair()) return false
        return when (role) {
            ScaleRole.Cup -> connection.connectSelectedScale(match)
            ScaleRole.Dose -> doseConnection.connectSelected(match)
        }
    }

    private fun cancelPendingScalePairing() = scalePairing.cancel()

    /** The scale session's UI, settings and verbs ([ScaleController]). */
    private val scaleController: ScaleController = ScaleController(
        lane = lane,
        json = json,
        bridge = bridge,
        scope = viewModelScope,
        uiState = { _ui.value },
        updateUi = { transform -> _ui.update(transform) },
        updateLive = { transform -> _live.update(transform) },
        appendLog = { appendLog(it) },
        notify = { notifyUser(it) },
        refusesOwnEdit = { refusesOwnEdit(it) },
        refreshStopTargets = { session.refreshStopTargetProjection() },
        presumeDead = { reason -> scale.presumeDead(reason) },
        presumeDoseDead = { reason -> doseScale.presumeDead(reason) },
        refreshDoseCapabilities = { refreshDoseScaleCapabilities() },
        markAppSleepRequest = { presence.markAppSleepRequest() },
        onCupReading = { refreshWeightChip() },
        broadcastEvent = { proxy.broadcastEvent(it) },
        persistPrefs = { persistPrefs() },
        scaleReady = { role ->
            val link = if (role == coffee.crema.core.ScaleRole.Dose) doseScale else scale
            link.state.value == ScaleBleManager.State.READY
        },
    )

    /**
     * The connected grinder (grinder-ble G2b): its BLE manager and the
     * controller that owns its lifecycle and folds its core events into the
     * UI. Not recorded by
     * [bleRecorder] (its `baseInfo` holds the serial and Wi-Fi name; the
     * core's own capture keeps it redacted).
     */
    private val grinder: coffee.crema.ble.GrinderBleManager = coffee.crema.ble.GrinderBleManager(
        transport = proxy.transport,
        bridge = bridge,
        recorder = bleRecorder,
        onCoreOutput = lane::deliver,
        onStatus = { line -> appendLog(line) },
        onIdentified = { model, caps -> grinderController.onIdentified(model, caps) },
        onMismatch = { grinderController.onMismatch() },
    )

    /**
     * Flow calibration (#674): the core's view, its actions, the profile
     * sheet and the Undo snackbars. Refreshed on the events below, which are
     * registered here, before any output applies.
     */
    internal val flowCal: FlowCalController = FlowCalController(
        core = object : FlowCalController.Core {
            override fun flowCalViewJson() = bridge.flowCalViewJson()
            override fun flowCalSetSwitch(on: Boolean, nowMs: ULong) = bridge.flowCalSetSwitch(on, nowMs)
            override fun flowCalSetFixed(profileId: String, multiplier: Float?, nowMs: ULong) =
                bridge.flowCalSetFixed(profileId, multiplier, nowMs)
            override fun flowCalSetMachineDefault(multiplier: Float, nowMs: ULong) =
                bridge.flowCalSetMachineDefault(multiplier, nowMs)
            override fun flowCalRelearn(profileId: String, nowMs: ULong) = bridge.flowCalRelearn(profileId, nowMs)
            override fun flowCalUndo(profileId: String?, nowMs: ULong) = bridge.flowCalUndo(profileId, nowMs)
            override fun flowCalResolveAttention(keep: Boolean, nowMs: ULong) =
                bridge.flowCalResolveAttention(keep, nowMs)
            override fun flowCalDismissSuggestion(profileId: String) = bridge.flowCalDismissSuggestion(profileId)
            override fun flowCalTryAgain() = bridge.flowCalTryAgain()
            override fun flowCalShotLineJson(shotId: String, profileId: String?) =
                bridge.flowCalShotLineJson(shotId, profileId)
            override fun retentionViewJson() = bridge.retentionViewJson()
            override fun retentionUseDefaults() = bridge.retentionUseDefaults()
            override fun retentionLearnAgain() = bridge.retentionLearnAgain()
            override fun retentionShotSuffix(estimateModelShots: UInt?) = bridge.retentionShotSuffix(estimateModelShots)
        },
        deliver = { lane.deliver(it) },
        nameOf = { id -> _ui.value.profiles.firstOrNull { it.id == id }?.name ?: "a profile" },
        persist = {
            val blob = runCatching { bridge.flowCalibrationJson() }.getOrNull()
            if (blob != null) {
                viewModelScope.launch {
                    runCatching { flowCalibrationStore.save(blob) }
                        .onFailure { appendLog("Flow calibration save failed: ${it.message}") }
                }
            }
        },
        notify = { notifyUser(it) },
        scaleConnected = { _ui.value.scaleState == ScaleBleManager.State.READY },
        log = { appendLog(it) },
    ).also { fc ->
        lane.on<Event.FlowCalibrationChanged> { fc.onChanged() }
        lane.on<Event.MmrValue> { e -> if (e.content.register == MmrRegister.CalibrationFlowMultiplier) fc.refresh() }
        lane.on<Event.MachineStateChanged> { fc.refresh() }
        lane.on<Event.ShotStarted> { fc.refresh() }
        lane.on<Event.ShotCompleted> { fc.refresh() }
    }

    private val grinderController: GrinderController = GrinderController(
        scope = viewModelScope,
        lane = lane,
        manager = grinder,
        bleScanner = bleScanner,
        transport = proxy.transport,
        uiState = { _ui.value },
        updateUi = { transform -> _ui.update(transform) },
        updateLive = { transform -> _live.update(transform) },
        appendLog = { appendLog(it) },
        notify = { notifyUser(it) },
        persistPrefs = { persistPrefs() },
        addFromCatalogue = { presetId -> library.addGrinder("", presetId) },
        setCoreLink = { id -> lane.deliver(bridge.setGrinderLink(id)) },
        effectiveState = { effectiveState() },
        setCorePaused = { paused -> lane.deliver(bridge.setGrinderFollowPaused(paused)) },
        applyBag = { target, now ->
            lane.deliver(bridge.grinderApply(json.encodeToString(coffee.crema.core.GrinderApplyTarget.serializer(), target), now.toULong()))
        },
        undoApply = { now -> lane.deliver(bridge.grinderApplyUndo(now.toULong())) },
        applyRecipe = { pick, now ->
            lane.deliver(bridge.grinderPickRecipe(coreJson.encodeToString(coffee.crema.core.RecipeGrinderPick.serializer(), pick), now.toULong()))
        },
        setCoreRecipe = { id, model -> bridge.setBrewRecipe(id, model) },
        coreLiveSettings = { bridge.grinderLiveSettings() },
        // The collar sets Brew's grind: the typed-grind path, persisted and mirrored.
        applyFollowGrind = { grind -> machine.execute(MachineCommand.SetGrind(grind)) },
    )

    /** The milk thermometer (#853, alpha): its BLE manager, and the controller
     *  that owns its lifecycle. */
    private val thermometer = coffee.crema.ble.ThermometerBleManager(
        transport = proxy.transport,
        bridge = bridge,
        recorder = bleRecorder,
        onCoreOutput = lane::deliver,
        onStatus = { line -> appendLog(line) },
    )

    /** Steam from milk weight (#848): the view, the calibration and its store. */
    internal val steamMilk = SteamMilkController(
        scope = viewModelScope,
        lane = lane,
        bridge = bridge,
        store = steamCalibrationStore,
        uiState = { _ui.value },
        updateUi = { transform -> _ui.update(transform) },
        // The picked recipe's Steam step takes its time from these before Start.
        changed = { if (_ui.value.recipeRun.steam != null) session.refreshCup() },
        log = { appendLog(it) },
    )

    /** Whether a milk probe may stop steam (#857). */
    internal val milkStop = MilkStopController(
        scope = viewModelScope,
        lane = lane,
        bridge = bridge,
        store = milkStopStore,
        uiState = { _ui.value },
        updateUi = { transform -> _ui.update(transform) },
        log = { appendLog(it) },
        cue = { guided.playBrewCue("boundary") },
    )

    private val thermometerController: ThermometerController = ThermometerController(
        scope = viewModelScope,
        lane = lane,
        manager = thermometer,
        bleScanner = bleScanner,
        transport = proxy.transport,
        uiState = { _ui.value },
        updateUi = { transform -> _ui.update(transform) },
        appendLog = { appendLog(it) },
        persistPrefs = { persistPrefs() },
    )

    init {
        // The milk probe's view: what a hub sends its remotes. A remote shows
        // the hub's instead.
        lane.on<Event.MilkProbe> { e ->
            if (_ui.value.mirror == null) _ui.update { it.copy(milkProbe = e.content.view) }
        }
        lane.on<Event.MilkLeadChanged> {
            val document = bridge.milkLeadJson()
            viewModelScope.launch {
                runCatching { milkLeadStore.save(document) }
                    .onFailure { appendLog("Milk thermometer lead save failed: ${it.message}") }
            }
        }
        // A Bengle's own sample, for its wired milk probe (#853). A remote
        // reads the hub's view, not the sample.
        lane.on<Event.MmrValue> { e ->
            if (e.content.register == MmrRegister.MachineModel && _ui.value.multiDevice.proxyRole != "secondary") {
                ble.onMachineModel(e.content.value)
            }
        }
    }

    /**
     * The device-connection controller (review #43) — DE1/scale connect and
     * disconnect verbs, the manager-state collectors, the Bluetooth-adapter
     * watcher, per-device auto-connect, the scale heartbeat, and the DE1
     * keep-awake tick. A self-contained sibling of [proxy] / [visualizer] /
     * [drive]; its [ConnectionController.State] is mirrored into [MainUiState]
     * in `init`. The managers themselves stay fields of this VM (their core
     * output and command routing are VM concerns); the controller owns their
     * connection lifecycle. Whole-app reactions stay here as callbacks.
     */
    /** Companion-device associations + presence (Android CDM; optional per
     *  device, user-approved via the system dialog). */
    private val companion = coffee.crema.ble.companion.CompanionCoordinator(
        coffee.crema.ble.companion.AndroidCompanionGateway(app),
        coffee.crema.ble.companion.CompanionPresence.presence,
    )

    private val connection: ConnectionController = ConnectionController(
        app = app,
        scope = viewModelScope,
        coreDispatcher = lane.dispatcher,
        ble = ble,
        scale = scale,
        bleScanner = bleScanner,
        transport = proxy.transport,
        appendLog = { appendLog(it) },
        persistPrefs = { persistPrefs() },
        onConnectStarted = { _live.update { it.copy(eventLog = emptyList()) } },
        onDe1SessionClosed = { session.clearDe1SessionUi() },
        onScaleSessionClosed = { scaleController.clearScaleSessionUi() },
        // Foreground, unlock, Bluetooth back on, presence: the grinder too.
        kickOthers = { trigger ->
            grinderController.kickReconnect(trigger)
            thermometerController.kickReconnect(trigger)
            doseConnection.kick(trigger)
        },
        onDe1Ready = {
            // The `de1Connected` webhook (#661). The firmware label can land a moment later: null then.
            effectiveState().let { s ->
                webhooks.fire(
                    "de1Connected",
                    coffee.crema.net.de1ConnectedPayload(
                        // No device id: the DE1's Bluetooth address is a hardware id, not for a third party.
                        s.de1Firmware, s.de1MachineInfo[MmrRegister.MachineModel]?.toLong(), null, null,
                    ),
                )
            }
            // Into a DE1 still in a flash / reboot window, nothing but the
            // flash's own build read (audit H2); [afterFirmwareRelease] runs
            // these once it lets go.
            if (firmwareHolds()) {
                appendLog("Firmware: DE1 ready during a firmware update — connect setup deferred")
            } else {
                session.readMachineInfo()
                session.sweepRunner.onReady()
            }
            // The DE1 this link is to: a scheduled wake goes out only to the
            // one its alarm was armed for (B1-4 review 1).
            // Another than the paired one ends what was asked of that one.
            ble.connectedAddress?.let { if (bridge.setDe1LinkId(it)) window.onDe1Gone() }
            presence.linkIdleSleep(true)
            // Re-assert the stop targets on every (re)connect. The core now
            // carries them across `reset()` itself, so this is belt-and-braces
            // — but it is the only thing standing between a GHC-started shot
            // and an unarmed auto-stop if the core is ever rebuilt some other
            // way (geota/crema#56). Pure core state, no BLE.
            session.pushStopTargets()
            steamMilk.onDe1Ready()
            // A disconnect or another DE1 resets the core, milk stop and all.
            milkStop.push()
            // "Keep connected in the background" sets up Android's "nearby"
            // association once — a few seconds in, once the machine state is
            // known (it only runs on an idle machine).
            presence.scheduleNearbySetup()
        },
        // The core's profile sync forgets what this connection pushed when
        // the link drops (`de1LinkLost` / `reset`) and uploads again after
        // the next connect sweep.
        onDe1Dropped = {
            // A shot can't run on without the link: the waiting connects go.
            proxy.transport.setShotActive(false)
            firmwareCtl.setupDone = false
            session.endMachineInfo()
            session.sweepRunner.onDropped()
            presence.linkIdleSleep(false)
            // A steam-timeout packet still queued was for this link (#847).
            steamMilk.onDe1Dropped()
            // The last state the DE1 reported is history once the link is
            // gone. Until the next connect's StateInfo seed read lands, the
            // Brew hero must say "syncing", not replay "Idle" from before the
            // drop (BrewReadiness).
            _ui.update { it.copy(machineState = null, machineStateName = null, machineSubstate = null) }
        },
        pushRoster = { proxy.pushRoster() },
        refreshAdvertisement = { proxy.refreshAdvertisement() },
        heartbeatIntervalMs = { _ui.value.scaleCapabilities?.heartbeat_interval_ms?.toLong() },
        sendScaleHeartbeat = { lane.deliver(bridge.scaleHeartbeat()) },
        isAppForeground = { presence.appInForeground },
        timeline = coffee.crema.diag.ReconnectTimelines.recorder,
        companion = companion,
        presenceEvents = coffee.crema.ble.companion.CompanionPresence.events,
        doseScaleAddresses = { listOf(doseScale.connectedAddress, doseConnection.state.value.rememberedAddress) },
        isRemote = { proxy.state.value.role == "secondary" },
    )

    /**
     * Presence ([PresenceController]): the screensaver, the idle-sleep timer,
     * sleep-on-quit, app foreground and the companion "nearby" setup. Built
     * after [connection] and [companion]; its lambdas reach later members only
     * when invoked.
     */
    private val presence: PresenceController = PresenceController(
        lane = lane,
        bridge = bridge,
        scope = viewModelScope,
        uiState = { _ui.value },
        updateUi = { transform -> _ui.update(transform) },
        appendLog = { appendLog(it) },
        notify = { notifyUser(it) },
        persistPrefs = { persistPrefs() },
        firmwareHolds = { firmwareHolds() },
        de1Ready = { ble.state.value == De1BleManager.State.READY },
        wake = { wake() },
        quitSleepWrite = { session.launchQuitSleepWrite() },
        companion = companion,
        connectionState = { connection.state.value },
        connectTo = { connection.connectTo(it) },
        disconnect = { disconnect() },
        setBackgroundStartAllowed = { bgConnection.setBackgroundStartAllowed(it) },
        appInForeground = startMode == coffee.crema.SessionMode.Activity,
        onIdleSleepTick = {
            if (keepAliveLock.onIdleSleepTick()) pushKeepAliveLock()
        },
        scheduleJson = {
            json.encodeToString(
                coffee.crema.core.MachineSchedule.serializer(),
                _ui.value.machineSchedule ?: coffee.crema.core.MachineSchedule(enabled = false),
            )
        },
    )

    /** One store reload at a time: a double tap, or both banner buttons. */
    private val storeReload = kotlinx.coroutines.sync.Mutex()

    /** Every store file reported unreadable this process (see [KeptAsideNotices]). */
    private var keptAside: List<KeptAside> = emptyList()

    /** This VM's reconnect-timeline hook. The deferred teardown in
     *  [onCleared] releases exactly this one (and [presence] its sleep-on-quit
     *  registration), so a VM built meanwhile keeps its own (final cohort
     *  review 2026-10-28, 04 P3-1). */
    private val timelineLogHook: (coffee.crema.ble.ReconnectTimeline) -> Unit = { appendLog(it.compactLine()) }

    /**
     * The headless window (#821, session-holder deep dive §7.3): a wake or
     * sleep of the DE1 with no screen, started by the session owner
     * ([coffee.crema.SessionOwner.startWindow]). Main thread; its core events
     * come over from the lane. Built after [bgConnection], [presence] and
     * [connection], whose members its port reaches only when called.
     */
    private val window: coffee.crema.headless.HeadlessWindow = coffee.crema.headless.HeadlessWindow(
        coffee.crema.headless.AndroidWindowPort(
            app = app,
            bridge = bridge,
            deliver = { raw, guard -> lane.deliver(raw, beforeDe1Write = guard) },
            notificationAuthorized = { receipt -> notificationSleepAuthorized(receipt) },
            latestState = { latestDe1State() },
            leg = bgConnection,
            keepAwake = { presence.idleActivity(coffee.crema.core.IdleActivity.Command) },
            preflight = { windowPreflight() },
            de1Ready = { connection.state.value.de1 == De1BleManager.State.READY },
            endSession = { endWindowSession() },
            appendLog = { appendLog(it) },
        ),
    )

    /** The window's periodic deadline check while one runs. */
    private var windowTicker: kotlinx.coroutines.Job? = null

    /** The remembered devices are in [connection] (the prefs load hands them
     *  over after [SettingsController.markLoaded]): the window's "no DE1 is
     *  paired" check waits for this, not for the prefs. Main thread. */
    private var devicesHydrated = false

    // ── Declared above every `init` block too (P3-2) ──────────────────────
    // Moved up from their feature sections below, in their original order,
    // so that no property is declared after an `init` block.

    /** The whole startup load (library, prefs, custom profiles, …). Tests wait
     *  for it: [SettingsController.ready] completes partway through. */
    @androidx.annotation.VisibleForTesting
    internal lateinit var startupLoad: kotlinx.coroutines.Job

    /** The startup delivery of a capture a kill left pending (#1040 review 2). */
    @Volatile internal var recipeBootRecovery: kotlinx.coroutines.Job? = null

    /** The sync controllers' own-state loads, apart from [startupLoad]. */
    @androidx.annotation.VisibleForTesting
    internal lateinit var ownStateLoads: List<kotlinx.coroutines.Job>

    /** The shot history's load (and, on the first launch, its move to
     *  `shots.db`), apart from [startupLoad] so prefs and auto-connect never
     *  wait on it (#310 P3a). */
    @androidx.annotation.VisibleForTesting
    internal lateinit var historyLoad: kotlinx.coroutines.Job

    /** The home-screen widget's snapshots (#824), headless too. Declared above
     *  the init block that loads the prefs, which start it: that load can
     *  land before this constructor returns. */
    private val widgetWriter by lazy {
        coffee.crema.widget.WidgetSnapshotWriter(
            context = getApplication(),
            scope = viewModelScope,
            changes = ui,
            ready = { devicesHydrated },
            shotsReady = { library.rowsReady },
        ) {
            val fw = firmware.ui.value
            coffee.crema.widget.widgetSnapshotOf(
                effectiveState(),
                _live.value,
                coffee.crema.widget.WidgetFacts(
                    nowMs = System.currentTimeMillis(),
                    elapsedMs = SystemClock.elapsedRealtime(),
                    firmwareUpdate = fw.running || fw.holdsLink,
                    canPower = noticeMachine() != null,
                    asking = window.asking,
                    warmupModel = bridge::warmupModelJson,
                    shot = library::findShot,
                ),
            )
        }
    }

    // ── `init` blocks: every property is declared above this point (P3-2) ──

    init {
        // Multi-device (M2): start the persisted proxy role (a primary's relay,
        // a secondary's mirror link), arm the recorder gate, start NSD peer
        // discovery and advertise this instance. First, so the managers'
        // transport is the role's before anything can drive it, and here, not
        // in the controller's construction: it reaches [bleRecorder]/[ble].
        proxy.start()
        // A headless start runs behind the app: its scan is a balanced one.
        proxy.transport.setAppForeground(startMode == coffee.crema.SessionMode.Activity)
        // Already a hub or remote (API 37+): it needs local network access
        // now. No dialog when Nearby devices is already allowed.
        afterFirstForeground { if (proxy.state.value.role != "normal") localNetwork.ask() }
        // Seed the recipe library from disk and keep the custom-method labels current.
        guided.load()
        // MQTT starts once its settings and password load, if it is on (#827).
        mqtt.start()
        // Temporary backup files a killed process left (#310 P2a).
        viewModelScope.launch(kotlinx.coroutines.Dispatchers.IO) { sweepBackupTemp(app.cacheDir, keepMs = 0) }
    }

    init {
        // The headless window's inputs: the service's foreground answer (main
        // thread), and the core's events, moved from the lane to Main.
        bgConnection.onServiceForeground = { ok -> window.onServiceForeground(ok) }
        lane.on<Event.MachineStateChanged> { event ->
            val state = event.content.state
            val asleep = state == coffee.crema.core.MachineState.Sleep || state == coffee.crema.core.MachineState.GoingToSleep
            // Seen asleep: an unattended wake's backstop has nothing to sleep.
            if (asleep) viewModelScope.launch(Dispatchers.IO) { coffee.crema.headless.WakeAlarms.cancelBackstop(app) }
            onMain {
                window.onMachineState(asleep)
                keepAliveLock.onMachineState(asleep)
                pushKeepAliveLock()
            }
        }
        // The scheduled wake's alarm (B1-4): it arms for a DE1 last seen as
        // a classic one, and the next wake once one came due in process.
        lane.on<Event.MmrValue> { event ->
            val address = ble.connectedAddress
            if (event.content.register == MmrRegister.MachineModel && address != null) {
                viewModelScope.launch(Dispatchers.IO) { coffee.crema.headless.WakeAlarms.noteModel(app, address, event.content.value) }
            }
        }
        // An occurrence fired (by the tick or the alarm): its latch is kept
        // now, on the lane, before the write this output carries goes out,
        // so a new process never fires it again (B1-4 review 3).
        lane.on<Event.ScheduleDue> {
            runCatching { coffee.crema.headless.WakeAlarms.saveLatch(app, bridge.scheduleLatch()) }
            viewModelScope.launch(Dispatchers.IO) { coffee.crema.headless.WakeAlarms.rearm(app) }
        }
        // A wake nobody watches went out: its cap's backstop outlives the
        // process (B1-4 review 4).
        lane.on<Event.UnattendedWake> { event ->
            val cap = event.content.cap_min.toInt()
            viewModelScope.launch(Dispatchers.IO) { coffee.crema.headless.WakeAlarms.noteUnattendedWake(app, cap) }
        }
        lane.on<Event.TimeToReady> { event ->
            val minutes = event.content.view.secs?.toLong()?.takeIf { it > 0 }?.let { ((it + 59) / 60).toInt() }
            onMain { window.onTimeToReady(minutes) }
        }
    }

    init {
        // Unreadable store files: the stores move them aside as they load and
        // report here; tell the user once instead of showing silently-empty data.
        viewModelScope.launch {
            KeptAsideNotices.pending.collect { pending ->
                if (pending.isEmpty()) return@collect
                keptAside = keptAside + KeptAsideNotices.drain()
                val msg = KeptAsideNotices.message(keptAside)
                appendLog(msg)
                _ui.update { it.copy(storedData = it.storedData.copy(keptAsideNotice = msg)) }
            }
        }
        // A store that couldn't be read refuses saves: the banner stays while it does.
        viewModelScope.launch {
            Stores.refused.collect { refused -> _ui.update { it.copy(storedData = it.storedData.copy(refusedStores = refused)) } }
        }
        // A save that came before its store loaded was refused: say so, once.
        viewModelScope.launch {
            SaveFloor.pending.collect { pending ->
                // Only the newest session's: a ViewModel on its way out would take
                // the notice to a screen that's gone.
                if (pending.isNotEmpty() && SafeFile.isCurrentSession(saveSession)) {
                    SaveFloor.drain().forEach { notifyUser(SaveFloor.message(it)) }
                }
            }
        }
        // What Brew has selected goes to the core as it changes: the core
        // freezes it at shot start, whoever starts the shot (REVIEW-CORE H3).
        // [ui] is what the screens show: on a remote, the hub's selections, so
        // its mirror copy of the hub's shot is labelled the way the hub's is.
        viewModelScope.launch {
            ui.map { library.shotSelectionsOf(it) }
                .distinctUntilChanged()
                .collect {
                    library.pushShotSelections(it)
                    behind.check()
                }
        }
        // The shot behind the graph follows the profile, the recipe and its step,
        // and is read again when the history changes and once a shot is over.
        session.onCupRead = behind::check
        viewModelScope.launch { _ui.state.map { it.recipeRun.view }.distinctUntilChanged().collect { behind.check() } }
        viewModelScope.launch {
            _ui.state.map { it.shotInProgress }.distinctUntilChanged().collect { running -> if (!running) behind.refresh() }
        }
        viewModelScope.launch {
            library.historyIndexReads.collectLatest { reads ->
                if (reads == null) return@collectLatest behind.changed(null)
                var last = 0L
                reads.notices.onSubscription { behind.changed(null) }.collect {
                    // A gap: a notice was missed.
                    behind.changed(it.change.takeIf { _ -> last == 0L || it.n == last + 1 })
                    last = it.n
                }
            }
        }
        // Devices → Grinder "Apply bag and recipe settings to the grinder" goes to the
        // core as it changes (and once at start): off, a bag pick writes
        // nothing to the grinder (grind-by-weight GW3).
        viewModelScope.launch {
            _ui.state.map { it.grinderApplySettings }
                .distinctUntilChanged()
                .collect { on -> lane.deliver(bridge.setGrinderApplyEnabled(on)) }
        }
        // Brew's recipe and the active grinder's model (#861): a recipe's
        // grinder settings go out only while both are the pick's.
        viewModelScope.launch {
            _ui.state.distinctUntilChangedBy { it.selectedRecipeId() to it.activeGrinderModel() }
                .collect { grinderController.pushBrewRecipe(it) }
        }
        // Brew's recipe itself (#1216): its hand brew sets how much the dose
        // scale takes, and a scale button starts no shot while it is picked
        // (#700). None once Brew no longer has it (deleted, or gone in a
        // restore); before the library and the boot are known, one that can't
        // be read says nothing.
        viewModelScope.launch {
            _ui.state.distinctUntilChanged { a, b ->
                a.activeRecipeId == b.activeRecipeId && a.brewLibrary === b.brewLibrary && a.recipeRun.booted == b.recipeRun.booted &&
                    a.profiles === b.profiles && drinkProfiles(a) == drinkProfiles(b)
            }
                .map { st ->
                    val known = st.builtinRecipes.isNotEmpty() && st.recipeRun.booted
                    val id = if (known) st.selectedRecipeId() else st.activeRecipeId
                    val doc = id?.let(guided::recipeDocJson)
                    Triple(id, doc, doc?.let { recipeRun.pickedProfiles(it)?.toString() })
                }
                .distinctUntilChanged()
                .collect { (id, doc, shotProfiles) ->
                    if (id != null && doc == null) return@collect
                    val name = doc?.let { (runCatching { json.parseToJsonElement(it) }.getOrNull() as? kotlinx.serialization.json.JsonObject)?.get("name") as? kotlinx.serialization.json.JsonPrimitive }?.content
                    session.pushPickedRecipe(id, name ?: effectiveState().activeProfile()?.name.orEmpty(), doc, shotProfiles)
                }
        }
        // The stored containers (#670): the core recognises a vessel by them.
        viewModelScope.launch {
            _ui.state.map { it.containers }
                .distinctUntilChanged { a, b -> a === b }
                .collect {
                    scaleController.pushContainers(it.withTombstones())
                    // …and a hub's remotes pick from them (#677).
                    if (_ui.value.multiDevice.proxyRole == "primary") proxy.pushConfig()
                }
        }
        // A scale that's gone took its vessel with it, unreported (#670).
        viewModelScope.launch {
            _ui.state.map { it.scaleState to it.doseScale.link }
                .distinctUntilChanged()
                .collect { scaleController.syncVessels() }
        }
        // The hub's recipes, run and pick lock ride the snapshot (#859): a
        // change to what its remotes show of them re-sends it. The core's
        // fields stay equal while a step only runs.
        viewModelScope.launch {
            _ui.state
                .filter { it.multiDevice.proxyRole == "primary" && it.runsRecipes }
                .map { s -> listOf(s.recipeRun.view, s.brewLibrary.docRecipes, s.brewLibrary.brewRecipes, s.machineStateName, s.shotStarting, s.shotInProgress) }
                .distinctUntilChanged()
                .conflate()
                .map {
                    kotlinx.coroutines.delay(HUB_RECIPES_MIN_MS)
                    kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) { ownRecipeFields() }
                }
                .distinctUntilChanged()
                // A pick or a start pushes for its own changes too, often with this one in it.
                .collect { proxy.pushConfigIfChanged() }
        }
        // While hot water pours, picked recipe or not, its amount rides the
        // snapshot too: sent again each second. Its start and end are changes
        // of the machine's state, which the flow above sends.
        viewModelScope.launch {
            _ui.state
                .map { it.multiDevice.proxyRole == "primary" && it.runsRecipes && it.machineStateName == coffee.crema.core.MachineState.HotWater }
                .distinctUntilChanged()
                .collectLatest { pours ->
                    while (pours) {
                        kotlinx.coroutines.delay(HUB_WATER_MS)
                        proxy.pushConfig()
                    }
                }
        }
        // A hub's remotes hold no live copy of its stock or its bags: a change
        // to the active bag's weights, its name or its saved grind for the
        // active grinder re-sends the snapshot that carries them (#302, #488 S8).
        viewModelScope.launch {
            _ui.state.map { s -> Triple(s.activeBag()?.let { it.remaining to it.bagSize }, s.activeBag()?.name, s.savedGrindForBrew()) }
                .distinctUntilChanged()
                .collect { proxy.pushConfig() }
        }
        // The hub's weight estimate model rides the snapshot (#747): a change
        // to it re-sends it, so a remote's estimate follows the hub's.
        viewModelScope.launch {
            flowCal.ui.map { it.retention }
                .distinctUntilChanged()
                .collect { if (_ui.value.mirror == null) proxy.pushConfig() }
        }
        // Each finished reconnect episode → one compact line in the event log
        // (and so the diagnostics ring buffer).
        coffee.crema.diag.ReconnectTimelines.recorder.onFinished = timelineLogHook
        // A companion device appeared: the keep-alive may start now, even from
        // the background (the CDM exemption) — its own gates still apply. The
        // reconnect kick itself is the connection controller's.
        viewModelScope.launch {
            coffee.crema.ble.companion.CompanionPresence.events.collect { e ->
                if (e.present) bgConnection.onCompanionPresence()
            }
        }
    }

    /** The banner's Try again: load [store] from disk, only once it reads, as a
     *  load that still fails would empty what's in memory. Reading it first
     *  changes nothing, so saves stay refused until the real load. */
    fun retryStore(store: RefusedStore) = viewModelScope.launch {
        storeReload.withLock {
            val read = withContext(Dispatchers.IO) { SafeFile.peek(store.file) { it } }
            if (read is SafeLoad.Unavailable) {
                appendLog("Still couldn't read ${store.what}: ${read.error}")
                return@withLock
            }
            holdStoreReload?.invoke()
            reloadStore(store)
        }
    }

    /** One attempt at the history at a time. */
    private val historyWork = kotlinx.coroutines.sync.Mutex()

    /** Test seam: an attempt runs, or what follows it. */
    @androidx.annotation.VisibleForTesting
    internal val historyWorkForTest: Boolean get() = historyWork.isLocked || historyTry?.isActive == true
    private var historyTry: Job? = null

    /** Test seam: how many attempts have started. */
    @androidx.annotation.VisibleForTesting
    internal var historyTriesForTest = 0
        private set

    /** Try the history's store again: Settings' Try again after a failed move, the
     *  unavailable banner's, the timer's or a return to the front. An attempt that
     *  runs already is everyone's. */
    fun retryHistory() = viewModelScope.launch {
        if (!historyWork.tryLock()) return@launch
        historyTriesForTest++
        historyTry = coroutineContext[Job]
        try {
            library.retryHistory()
            recipeRun.historyOpened()
        } finally {
            historyWork.unlock()
        }
        library.syncHistoryIndex()
    }

    /** While trying again can help and Crema is in front: after 15 s, after 30 s,
     *  then every minute. A turn that falls in a shot or another flow is skipped. */
    private suspend fun retryHistoryByItself() {
        combine(_ui.state.map { it.historyRetries() }, inFront) { retries, front -> retries && front }
            .distinctUntilChanged()
            .collectLatest { on ->
                var wait = 15_000L
                while (on) {
                    delay(wait)
                    wait = if (wait < 30_000L) 30_000L else 60_000L
                    if (!_ui.value.machineTaken()) retryHistory().join()
                }
            }
    }

    private val inFront = MutableStateFlow(startMode == coffee.crema.SessionMode.Activity)

    /** Free up space's preview (#310 P6a): what deleting the unpinned shots before [beforeMs] would take. Null until it may run. */
    suspend fun planFreeUp(beforeMs: Long): coffee.crema.history.FreeUpPlan? = library.planFreeUp(beforeMs)

    /** Free up space's file backup waits for the save picker's answer here. */
    @Volatile private var freeUpSaveReply: kotlinx.coroutines.CompletableDeferred<Uri?>? = null

    /**
     * Free up space, as the user confirmed it (#310 P6a): back up [backup]-wise,
     * then delete, as one flow in the VM's scope, so closing the dialog cancels
     * nothing (REVIEW-440 B1). Nothing is deleted while any backup runs, when
     * the backup doesn't finish or isn't saved, or when it can't say which
     * shots it holds whole; of the shots [plan] named, only those it holds
     * whole go. Pinned shots and shots with something still to send to
     * Visualizer never go. There is no "delete anyway".
     */
    fun freeUpSpace(plan: coffee.crema.history.FreeUpPlan, backup: coffee.crema.history.FreeUpBackup) {
        if (_ui.value.freeUpRunning) return
        _ui.update { it.copy(storedData = it.storedData.copy(freeUpRunning = true)) }
        viewModelScope.launch {
            try {
                runFreeUp(plan, backup)
            } finally {
                freeUpSaveReply = null
                _ui.update { it.copy(storedData = it.storedData.copy(freeUpRunning = false, freeUpSave = null)) }
            }
        }
    }

    /** The save picker's answer for Free up space's backup: where to write it, or null when dismissed. */
    fun freeUpSaved(uri: Uri?) {
        freeUpSaveReply?.complete(uri)
    }

    private suspend fun runFreeUp(plan: coffee.crema.history.FreeUpPlan, backup: coffee.crema.history.FreeUpBackup) {
        fun nothing(why: String) = notifyUser("$why, so no shots were deleted")
        // A restore writes and removes rows by its own plan: the two never run together.
        if (restoreState() == coffee.crema.restore.RestoreState.RUNNING) return nothing("A restore is running")
        library.backupRunning()?.let { return nothing("Free up space waits while $it") }
        val whole: Set<String>? = when (backup) {
            coffee.crema.history.FreeUpBackup.NONE -> null
            coffee.crema.history.FreeUpBackup.FILE -> {
                val zip = library.buildFreeUpBackup() ?: return nothing("The backup didn't finish")
                val reply = kotlinx.coroutines.CompletableDeferred<Uri?>().also { freeUpSaveReply = it }
                _ui.update { it.copy(storedData = it.storedData.copy(freeUpSave = library.backupFileName())) }
                val uri = try {
                    reply.await()
                } finally {
                    _ui.update { it.copy(storedData = it.storedData.copy(freeUpSave = null)) }
                }
                if (uri == null) {
                    coffee.crema.ui.releaseBackupFile(zip.file)
                    return nothing("The backup wasn't saved")
                }
                if (!library.saveBackupFile(uri, zip.file)) return nothing("The backup couldn't be written")
                notifyUser("Backed up to file")
                zip.whole ?: return nothing("The backup couldn't say which shots it holds whole")
            }
            coffee.crema.history.FreeUpBackup.DRIVE -> {
                val done = drive.backupNowAwait() ?: return nothing("The Drive backup didn't finish")
                done.whole ?: return nothing("The backup couldn't say which shots it holds whole")
            }
        }
        val notInBackup = whole?.let { w -> plan.ids.filterNotTo(HashSet()) { it in w } }.orEmpty()
        val done = library.freeUpSpace(plan, notInBackup)
        done.refused?.let { return nothing("Free up space waits while $it") }
        notifyUser(freeUpDoneNotice(plan, done))
    }

    /** Free up space's report: what went, and what stayed and why. */
    internal fun freeUpDoneNotice(plan: coffee.crema.history.FreeUpPlan, done: coffee.crema.history.FreeUpResult): String {
        val date = java.text.DateFormat.getDateInstance(java.text.DateFormat.MEDIUM).format(java.util.Date(plan.beforeMs))
        val n = done.deleted
        val parts = buildList {
            add(if (n == 0) "No shots were deleted" else "Deleted $n shot${if (n == 1) "" else "s"} from before $date")
            if (plan.pinnedKept > 0) add("pinned shots were kept")
            when (done.backupKept) {
                0 -> Unit
                1 -> add("1 shot was kept: the backup didn't hold it whole")
                else -> add("${done.backupKept} shots were kept: the backup didn't hold them whole")
            }
            when (done.syncKept) {
                0 -> Unit
                1 -> add("1 shot waiting to reach Visualizer was kept")
                else -> add("${done.syncKept} shots waiting to reach Visualizer were kept")
            }
        }
        return parts.joinToString(". ")
    }

    /** The getting-full notice's Dismiss. */
    fun dismissStorageNotice() = library.dismissStorageNotice()

    /** Not now: the backup reminder (#619) stays away for another 14 days, and until there are newer shots. */
    fun dismissBackupReminder() = library.dismissBackupReminder()

    /** The lost banner's choice: rebuild from the snapshot, recover the old copy, or start empty.
     *  A recipe's shot that waits goes into the new history as an ordinary one (#1373). */
    fun resolveLostHistory(choice: LibraryController.LostChoice) = viewModelScope.launch {
        historyWork.withLock {
            library.resolveLostHistory(choice)
            recipeRun.historyOpened()
        }
        library.syncHistoryIndex()
    }

    // ── The stage-1 history index, for the debug screen (#310 A1) ──

    suspend fun historyIndexHealth(): coffee.crema.history.IndexHealth = library.historyIndexHealth()

    /** History's reads of the index, or null while it reads the in-memory rows (`index_fallback`, #310 A2). */
    val historyIndexReads: kotlinx.coroutines.flow.StateFlow<coffee.crema.history.HistoryIndexReads?> get() = library.historyIndexReads

    /** Why History reads the in-memory rows now, or null. */
    val historyIndexFallback: String? get() = library.historyIndexFallback

    suspend fun compareHistoryIndex(): coffee.crema.history.IndexComparison? = library.compareHistoryIndex()

    suspend fun rebuildHistoryIndex(): coffee.crema.history.IndexDiffReport? = library.syncHistoryIndex(force = true)

    /** The banner's Set this aside: move the unreadable file with the other
     *  kept-aside copies, offer it for sharing, and carry on without it. If the
     *  rename fails too, the banner stays. */
    fun putStoreAside(store: RefusedStore) = viewModelScope.launch {
        storeReload.withLock {
            if (library.recipeWaits && store.file.name == HistoryStore.FILE_NAME) {
                notifyUser("Store recovery waits for the recipe capture")
                return@withLock
            }
            val kept = withContext(Dispatchers.IO) { SafeFile.setAside(store.file) }
            if (kept == null) {
                appendLog("Couldn't set ${store.what} aside")
                return@withLock
            }
            KeptAsideNotices.report(KeptAside(store.what, kept, setAside = true))
            reloadStore(store)
        }
    }

    /** Load [store] into the UI state. Its saves, and those of any store loaded
     *  with it, open only once that has landed, and then stay refused if the
     *  load says so. Not on a ViewModel a newer one has replaced. */
    private suspend fun reloadStore(store: RefusedStore) {
        if (!SafeFile.isCurrentSession(saveSession)) return
        val files = reloadedWith(store.file)
        files.forEach(SafeFile::closeSaves)
        try {
            when (store.file.name) {
                LibraryStore.FILE_NAME -> {
                    library.loadLibrary()
                    library.migrateGrinderLibrary()
                }
                HistoryStore.FILE_NAME -> library.reloadHistory()
                SettingsStore.FILE_NAME -> loadPrefs()
                PinnedProfileStore.FILE_NAME, HiddenProfileStore.FILE_NAME, CustomProfileStore.FILE_NAME -> {
                    library.loadProfileMeta()
                    library.loadCustomProfiles()
                }
                RecipeFileStore.FILE_NAME, in coffee.crema.brew.RecipeLibraryStore.FILES -> guided.loadRecipes()
                MaintenanceStore.FILE_NAME -> maintenance.load()
                VisualizerStore.FILE_NAME -> visualizer.load()
                DecentStore.FILE_NAME -> decent.load()
                DriveStore.FILE_NAME -> drive.load()
            }
        } finally {
            files.forEach { SafeFile.openSaves(it, saveSession) }
        }
    }

    /** The store files a reload of [file] loads: the profile stores go together. */
    private fun reloadedWith(file: File): List<File> {
        val profiles = listOf(PinnedProfileStore.FILE_NAME, HiddenProfileStore.FILE_NAME, CustomProfileStore.FILE_NAME)
        return if (file.name in profiles) profiles.map { File(file.parentFile, it) } else listOf(file)
    }

    /** The kept-aside snackbar was dismissed or timed out. */
    fun consumeKeptAsideNotice() {
        _ui.update { it.copy(storedData = it.storedData.copy(keptAsideNotice = null)) }
    }

    /** Share the kept-aside copies (the snackbar's "Share") through the system
     *  share sheet, e.g. to attach to a bug report or recover by hand. */
    fun shareKeptAside() {
        consumeKeptAsideNotice()
        val files = keptAside.mapNotNull { it.keptAt }.filter { it.isFile }
        if (files.isEmpty()) return
        runCatching {
            // FileProvider only serves cacheDir/kept-aside/; copy, never move.
            val dir = File(getApplication<Application>().cacheDir, KEPT_ASIDE_DIR).apply { mkdirs() }
            val authority = "${coffee.crema.BuildConfig.APPLICATION_ID}.fileprovider"
            val uris = ArrayList(
                files.map { f ->
                    val copy = f.copyTo(File(dir, f.name), overwrite = true)
                    FileProvider.getUriForFile(getApplication(), authority, copy)
                },
            )
            val send = if (uris.size == 1) {
                Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uris[0])
            } else {
                Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
            }.apply {
                type = "application/octet-stream"
                putExtra(Intent.EXTRA_SUBJECT, "Crema: unreadable data files")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            val chooser = Intent.createChooser(send, "Share damaged files")
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            getApplication<Application>().startActivity(chooser)
        }.onFailure { notifyUser("Couldn't share the damaged files: ${it.message}") }
    }

    // The restore engine and its marker, declared before the init below:
    // its startup load reads [restoreEngine], and with tiny store files that
    // load can finish inside the constructor (#532 CI: an NPE on the lazy's
    // not-yet-set delegate).
    private val restoreMarker by lazy {
        coffee.crema.restore.RestoreMarkerStore(
            java.io.File(getApplication<Application>().filesDir, coffee.crema.restore.RestoreMarkerStore.FILE_NAME),
            json,
        )
    }

    /** The restore engine, over this ViewModel's stores. */
    internal val restoreEngine: coffee.crema.restore.RestoreEngine by lazy {
        coffee.crema.restore.RestoreEngine(
            library.restoreSink(
                LibraryController.RestoreDeps(
                    machineBusy = { _ui.value.shotInProgress || firmware.ui.value.holdsLink || firmware.ui.value.running },
                    totalLitres = { _ui.value.maintenance.totalLitres },
                    restoreRecipes = { r, m, d, h, p -> guided.restoreRecipes(r, m, d, h, p) },
                    restoreSettings = { p -> restoreSettingsNow(p) },
                    restoreMaintenance = { m -> maintenance.restoreNow(m) },
                    flowCalibrationRows = {
                        runCatching { FlowCalibrationStore.rowCount(bridge.flowCalibrationJson()) }.getOrNull()
                    },
                    restoreFlowCalibration = { blob, merge ->
                        runCatching {
                            flowCalibrationStore.restore(
                                blob, merge, bridge::loadFlowCalibrationJson,
                                bridge::mergeFlowCalibrationJson, bridge::flowCalibrationJson, ::appendLog,
                            ).also { if (it == FlowCalibrationStore.RestoreResult.Applied) flowCal.refresh() }
                        }.getOrDefault(FlowCalibrationStore.RestoreResult.Failed)
                    },
                ),
            ),
            restoreMarker,
            json,
        )
    }

    init {
        // Sleep-on-quit (see [PresenceController.installQuitSleep]).
        presence.installQuitSleep()
        // Mirror the proxy controller's state slice into the UI snapshot (the
        // same pattern as [visualizer]/[drive] below).
        viewModelScope.launch {
            proxy.state.collect { ps ->
                // Relay v4's one-time notices (spec §6.3, §6.4), shown once each.
                if (ps.keyResetNotice) {
                    notifyUser(KEY_RESET_COPY)
                    proxy.dismissKeyResetNotice()
                }
                _ui.update {
                    it.copy(
                        multiDevice = it.multiDevice.copy(
                            peers = ps.peers,
                            mirrorReconnecting = ps.mirrorReconnecting,
                            mirrorViewOnly = ps.mirrorViewOnly,
                            hubClockKnown = ps.hubClockKnown,
                            pendingPairing = ps.pendingPairing,
                            pairingSecondsLeft = ps.pairingSecondsLeft,
                            pairingLockedSecondsLeft = ps.pairingLockedSecondsLeft,
                            // Relay v4: the pins are the paired devices (never persisted with the prefs).
                            pairedDevices = ps.pairedRemotes.map { r -> PairedDevice(r.id, r.name, r.scope == "control", r.lastSeenMs) },
                            remoteConnecting = ps.remoteConnecting,
                            pairedHubs = ps.pairedHubs,
                            relayPairing = ps.pairing,
                            relayKeysUnavailable = ps.relayKeysUnavailable,
                            relayKeysDamaged = ps.relayKeysDamaged,
                            relayKeyResetNotice = ps.keyResetNotice,
                            relayNeedsRepair = ps.needsRepair,
                            relayUpgradeNotice = ps.upgradeNotice,
                            remotes = ps.remotes,
                            // The Welcome names the hub before its first snapshot does.
                            mirroringPrimaryName = ps.hubName.ifBlank { it.multiDevice.mirroringPrimaryName },
                            remoteHubHasMachine = ps.hubHasMachine,
                            refindGaveUp = ps.refindGaveUp,
                            hubStoppedHosting = ps.hubStoppedHosting,
                            hubHoldingMachine = if (ps.role == "normal") {
                                ps.peers.firstOrNull { p -> p.isMirrorSource && p.id != proxy.instanceId }
                            } else {
                                null
                            },
                            pairedHubPinned = ps.pairedHubPinned,
                        ),
                        // The link to the hub dropped: pending edits become
                        // unconfirmed (never resent) until it's back.
                        mirror = it.mirror?.let { m ->
                            if (ps.mirrorReconnecting && !m.reconnecting) m.reconnectingNow() else m
                        },
                    )
                }
            }
        }
        // Start the connection controller — the Bluetooth-adapter watcher, the
        // manager-state collectors, and the DE1 keep-awake tick — and mirror
        // its state slice into the UI snapshot.
        connection.start()
        doseConnection.start()
        // A shot (including a machine-side start) supersedes an open pairing
        // dialog or a selection still waiting for the previous link's BLE release.
        // Cancel the pending attachment; do not change either remembered assignment.
        viewModelScope.launch {
            _ui.state.map { it.scaleAssignmentIdle() }.distinctUntilChanged().collect { idle ->
                if (!idle) {
                    cancelPendingScalePairing()
                    _ui.update { ui ->
                        if (ui.forgetConfirm == coffee.crema.core.ForgetKind.Scale) ui.copy(forgetConfirm = null) else ui
                    }
                }
            }
        }
        viewModelScope.launch {
            doseConnection.state.collect { ds ->
                _ui.update {
                    it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(link = ds.link, reconnecting = ds.reconnecting, rememberedAddress = ds.rememberedAddress, rememberedName = ds.rememberedName)))
                }
            }
        }
        // Keep-alive service watcher: register the power receiver + evaluate.
        bgConnection.start()
        // A flash that was waiting for the DE1's power-cycle when the process
        // died comes back with its lock (audit M3).
        firmware.restore()
        // The firmware flash hears link loss from the core (de1LinkLost /
        // reset) and needs the recovery to re-read the build after the
        // power-cycle.
        viewModelScope.launch {
            var wasReady = false
            ble.state.collect { st ->
                coreTicker.onLinkState(st)
                // The wake stays armed through a drop: the BLE manager tells
                // the core (de1LinkLost), which keeps the session, and a
                // deadline such as a silent scale's dead timeout outlives the
                // link (#706). A stray wake is one extra tick.
                val ready = st == De1BleManager.State.READY
                if (ready && !wasReady) firmware.onLinkRestored(ble.connectedAddress)
                if (!ready && wasReady) firmware.onLinkLost()
                wasReady = ready
            }
        }
        // The lost-scale watchdog runs on the core clock: a scale alone keeps
        // it ticking (a scale-only session).
        viewModelScope.launch { scale.state.collect { coreTicker.onScaleState(it) } }
        // …and a grinder alone too: its first-reading and silence deadlines.
        viewModelScope.launch { grinder.state.collect { coreTicker.onGrinderState(it) } }
        viewModelScope.launch { thermometer.state.collect { coreTicker.onThermometerState(it) } }
        // A hub sends its grinder block to its remotes when it changes, at
        // most twice a second (grinder-ble §6.2), on its own: a turning collar
        // doesn't re-send the snapshot and its custom profile. A remote's
        // attach, and every snapshot, carry the current block too.
        viewModelScope.launch {
            kotlinx.coroutines.flow.combine(ui, _live) { s, l -> grinderSnapshot(s, l.grinderReading) }
                .distinctUntilChanged()
                .conflate()
                .collect {
                    runCatching { proxy.pushGrinder() }
                    kotlinx.coroutines.delay(GRINDER_SNAPSHOT_MIN_MS)
                }
        }
        // …and its dose follow (#667) with the dose scale's live weight, at
        // most twice a second: a live dose weight doesn't re-send the snapshot.
        viewModelScope.launch {
            kotlinx.coroutines.flow.combine(ui, _live) { s, l -> (s.hubDoseFollow(l) to doseScaleSnapshot(s)).takeIf { s.mirror == null } }
                .distinctUntilChanged()
                .conflate()
                .collect {
                    runCatching { proxy.pushDoseFollow() }
                    kotlinx.coroutines.delay(GRINDER_SNAPSHOT_MIN_MS)
                }
        }
        // …and the containers on its scales (#677): at once when what turns a
        // reading into the net weight moved, so a remote's weight is never
        // wrong for long, and at most twice a second when only the measures
        // did. With the dose scale's, its live weight, which is net too.
        viewModelScope.launch {
            kotlinx.coroutines.flow.combine(ui, _live) { s, l -> if (s.multiDevice.proxyRole == "primary") s.vesselInputs(l) else null }
                .distinctUntilChanged()
                .conflate()
                .map { runCatching { it?.snapshot() }.getOrNull() }
                .flowOn(kotlinx.coroutines.Dispatchers.Default)
                .sendVessels(GRINDER_SNAPSHOT_MIN_MS, SystemClock::elapsedRealtime) { withDose ->
                    if (withDose) runCatching { proxy.pushDoseFollow() }
                    runCatching { proxy.pushVessels() }
                }
        }
        // Whether its DE1 starts from the app (#860): read once a link, so a
        // snapshot sent before that gets a new one after it.
        viewModelScope.launch {
            _ui.state.map { it.startPolicy }
                .distinctUntilChanged()
                .collect { if (_ui.value.mirror == null) proxy.pushConfig() }
        }
        // A remote keeps its copy of each run the hub closes (#860).
        viewModelScope.launch {
            _ui.state.map { it.mirror?.snapshot?.lastRun }
                .distinctUntilChanged()
                .collect { last -> if (last != null) runCatching { library.keepMirrorRun(last) }.onFailure { appendLog("Mirror run failed: ${it.message}") } }
        }
        // …and its milk probe (#853), at the same pace.
        viewModelScope.launch {
            _ui.state.map { it.milkProbe.takeIf { _ -> it.mirror == null } }
                .distinctUntilChanged()
                .conflate()
                .collect {
                    runCatching { proxy.pushMilkProbe() }
                    kotlinx.coroutines.delay(GRINDER_SNAPSHOT_MIN_MS)
                }
        }
        // …and its steam from milk weight (#848), with the snapshot.
        viewModelScope.launch {
            _ui.state.map { s -> s.steamMilkSnapshot().takeIf { s.mirror == null } }
                .distinctUntilChanged()
                .conflate()
                .collect {
                    if (_ui.value.mirror == null) proxy.pushConfig()
                    kotlinx.coroutines.delay(GRINDER_SNAPSHOT_MIN_MS)
                }
        }
        viewModelScope.launch {
            _ui.state.map { brewScaleSnapshot(it).takeIf { _ -> it.mirror == null } }
                .distinctUntilChanged().collect { if (_ui.value.mirror == null) proxy.pushConfig() }
        }
        grinderController.start()
        thermometerController.start()
        viewModelScope.launch {
            var scaleWasReady = false
            connection.state.collect { cs ->
                if (!cs.bluetoothOn) cancelPendingScalePairing()
                // The `scaleConnected` webhook (#661), on the way into READY.
                val scaleReady = cs.scale == ScaleBleManager.State.READY
                if (scaleReady && !scaleWasReady) {
                    webhooks.fire("scaleConnected", coffee.crema.net.scaleConnectedPayload(_ui.value.scaleName ?: cs.rememberedScaleName))
                }
                scaleWasReady = scaleReady
                if (cs.scale == ScaleBleManager.State.DISCONNECTED && _ui.value.scaleState != cs.scale) scaleController.clearReading()
                _ui.update {
                    it.copy(
                        bleState = cs.de1,
                        scales = it.scales.copy(
                            cupScale = it.cupScale.copy(state = cs.scale, reconnecting = cs.scaleReconnecting),
                            rememberedScaleAddress = cs.rememberedScaleAddress,
                            rememberedScaleName = cs.rememberedScaleName,
                        ),
                        de1Device = it.de1Device.copy(
                            de1BluetoothAddress = cs.de1Address,
                            rememberedDe1Address = cs.rememberedDe1Address,
                            de1Reconnecting = cs.de1Reconnecting,
                        ),
                        bluetoothOn = cs.bluetoothOn,
                    )
                }
                // The background keep-alive is wanted whenever a DE1 connection
                // is live or being pursued (not idle / not user-disconnected).
                bgConnection.setDe1Active(
                    cs.de1 != De1BleManager.State.IDLE &&
                        cs.de1 != De1BleManager.State.DISCONNECTED,
                )
                window.onLink(cs.de1 == De1BleManager.State.READY)
                keepAliveLock.onLink(cs.de1 == De1BleManager.State.READY)
                pushKeepAliveLock()
            }
        }
        library.loadBuiltinProfiles()
        // The sync controllers' own state, apart from the row load below: a
        // failure there must not strand a sign-in (geota/crema#322). Whatever
        // touches that state waits for these, not for their place in a chain.
        ownStateLoads = listOf(
            loadOwnState("Visualizer") { visualizer.load() },
            loadOwnState("Decent") { decent.load() },
            loadOwnState("Google Drive") { drive.load() },
        )
        // The shot history loads on its own (#310 P3a): a first launch moves it
        // into shots.db, which mustn't hold up the prefs or auto-connect. Its
        // rows land atomically (UiStore.edit) and merge with what's there.
        historyLoad = viewModelScope.launch {
            holdStartupLoad?.await()
            // Not under an erase or a restore another ViewModel still runs
            // (review-947 follow-up 1). Only waits: the startup load holds the
            // lock meanwhile, and prefs never wait on the history (#310 P3a).
            coffee.crema.persist.StoreLock.awaitFree()
            library.loadHistory()
        }
        // The stage-1 index (#310 A1) once the rows are in: its boot check, and
        // a full diff on a miss, a batch at a time. Nothing reads it yet.
        // No water starts by itself from a window nobody has opened (#864).
        afterFirstForeground { pushWaterFollow() }
        afterFirstForeground {
            viewModelScope.launch(kotlinx.coroutines.Dispatchers.IO) {
                historyLoad.join()
                library.syncHistoryIndex()
            }
        }
        // The live libraries into the index as they change (#310 A2): its coffee scope,
        // effective tags and custom method labels read them. History reads the index
        // only once they're in.
        viewModelScope.launch(kotlinx.coroutines.Dispatchers.IO) {
            historyLoad.join()
            library.libraryLoaded.await()
            ui.map { Triple(it.beans, it.roasters, it.customMethods) }
                .distinctUntilChanged()
                .collectLatest {
                    kotlinx.coroutines.delay(LIVE_SETTLE_MS)
                    library.mirrorHistoryLive(ui.value)
                }
        }
        // The bag the editor is on, deleted elsewhere while open (PLAN follow-up 10).
        viewModelScope.launch {
            _ui.state.map { Triple(it.editingBeanId, it.beans, it.draftBean) }
                .distinctUntilChanged()
                .collect { library.watchEditedBag(_ui.value) }
        }
        // The other persisted stores in one coroutine, sequentially.
        startupLoad = viewModelScope.launch {
            holdStartupLoad?.await()
            // After an erase another ViewModel still runs, never beside it
            // (review-947 follow-up 1).
            coffee.crema.persist.StoreLock.mutex.withLock {
                // Even if this device never opens Display or a screensaver,
                // remove abandoned source input and reconcile exact owned grants.
                // This is local-only; no provider listing or image decode.
                if (!coffee.crema.saver.SaverFolder(app).cleanupAtLoad()) {
                    notifyUser("Couldn't clear temporary screensaver photos; cleanup will be retried")
                }
                // The steam calibration (#848) before the settings, whose load
                // starts the DE1's connect.
                runCatching { steamMilk.seed() }
                    .onFailure { appendLog("Steam calibration load failed: ${it.message}") }
                // And whether a milk probe may stop steam (#857), the same way.
                runCatching { milkStop.seed() }
                    .onFailure { appendLog("Milk probe answer load failed: ${it.message}") }
                library.loadLibrary()
                loadPrefs()
                // Grinder records and bag grinds (#488): once the library and the
                // settings (whose grinderModel it reads) are in.
                library.migrateGrinderLibrary()
                // Seed the learned SAW drip model into the core (it survives
                // bridge.reset() in-core, so startup is the only seed point).
                // A corrupt blob is quarantined, not lost (SawModelStore.seed).
                runCatching { sawModelStore.seed(bridge::loadSawModelJson, ::appendLog) }
                    .onFailure { appendLog("SAW model seed failed: ${it.message}") }
                // The flow-calibration ledger (#673), the same way.
                runCatching { flowCalibrationStore.seed(bridge::loadFlowCalibrationJson, ::appendLog) }
                    .onFailure { appendLog("Flow calibration seed failed: ${it.message}") }
                flowCal.refresh()
                // The learned warm-ups (#671); an unparsable blob loads empty.
                runCatching { warmupModelStore.load().let { bridge.loadWarmupModelJson(it) } }
                    .onFailure { appendLog("Warm-up model seed failed: ${it.message}") }
                // The thermometers' learned leads (#853), the same way.
                runCatching { milkLeadStore.load().let { bridge.loadMilkLeadJson(it) } }
                    .onFailure { appendLog("Milk thermometer lead load failed: ${it.message}") }
                library.loadProfileMeta()
                library.loadCustomProfiles()
                // Seed the core's stop targets from the profile just restored.
                // Startup restore doesn't go through setActiveProfile, so without
                // this the core holds no weight/volume/max-time target until the
                // first app-started shot — and a shot started at the machine's GHC
                // never triggers that push, so it would arm nothing at all
                // (geota/crema#56). Pure core state; safe while disconnected.
                session.pushStopTargets()
                maintenance.load()
                // Descale due, from here on (after the prefs gave the device's role) (#825).
                viewModelScope.launch {
                    _ui.state.map { it.maintenance to it.maintenanceReadout }
                        .distinctUntilChanged()
                        .collect { (state, readout) -> checkDescaleDue(state, readout) }
                }
                // A restore a kill left part-way says so; one that finished runs its deletes.
                restoreEngine.checkAtBoot()?.let { name ->
                    _ui.update { it.copy(storedData = it.storedData.copy(interruptedRestore = name)) }
                    notifyUser("Your last restore from $name didn't finish. Run it again to complete it.")
                }
                // A local recipe capture a kill left in its journal or inbox is
                // delivered now, whatever the route, once this load lets go of
                // the store lock (#1040 review 2).
                recipeBootRecovery = viewModelScope.launch { library.recoverRecipeCaptures() }
                // A finished restore's deletes a waiting capture held back go
                // after that capture, never before it (#1047 review 2).
                finishOwedRestoreDeletes()
                // UI-only work: a headless session runs it at its first foreground.
                afterFirstForeground {
                    // Uploads that failed last time retry now (F17).
                    visualizer.drainSoon()
                    // Daily Visualizer Premium check (gates the edit sync's Premium-only fields).
                    visualizer.refreshPremiumIfStale()
                    sharing.start()
                    // Daily automatic Drive backup (issue #36) — after the prefs (the
                    // toggle); it waits for the Drive tokens itself, and for the rows.
                    // The rows land whatever the store's health: what holds the backup
                    // back from a store that came up lost or unavailable is
                    // `Stores.unhealthy()`, which the store's health is recorded in.
                    viewModelScope.launch {
                        library.awaitRows()
                        drive.autoBackupIfDue(_ui.value.autoDriveBackup, _ui.value.driveBackupWeekly, _ui.value.driveBackupWifiOnly)
                    }
                    // Daily automatic release check (opt-in, default off).
                    maybeAutoUpdateCheck()
                }
            }
        }
        startupLoad.invokeOnCompletion {
            // A load that failed before the prefs still lets a hub serve.
            settings.ready.complete(Unit)
        }
        // Once startup has loaded (outside its store lock, which the route's
        // cut takes), the recipe route opens, or recipes are off (R12).
        viewModelScope.launch {
            startupLoad.join()
            recipeRun.boot()
            retryHistoryByItself()
        }
        presence.startScreensaverClock(_ui.state)
        // Mirror the Visualizer controller's state into the UI snapshot.
        viewModelScope.launch {
            visualizer.state.collect { vs ->
                _ui.update { it.copy(visualizer = vs) }
            }
        }
        // Mirror the Decent account controller's state (#84).
        viewModelScope.launch {
            decent.state.collect { ds ->
                _ui.update { it.copy(decent = ds) }
            }
        }
        // Mirror the Drive controller's state into the UI snapshot.
        viewModelScope.launch {
            drive.state.collect { ds ->
                _ui.update { it.copy(drive = ds) }
            }
        }
    }

    /** One controller's own-state load. A failure is logged here: the controller
     *  has already let its waiters go, refusing, so nothing runs on its defaults. */
    private fun loadOwnState(service: String, load: suspend () -> Unit) = viewModelScope.launch {
        // Not under an erase another ViewModel still runs (review-947 follow-up 1).
        coffee.crema.persist.StoreLock.awaitFree()
        runCatchingCancellable { load() }.onFailure { appendLog("$service state load failed: ${it.message}") }
    }

    /** Select the Brew header's active profile. (M1: display only — uploading the
     *  profile to the DE1 on Coffee is the M2 gated-start sequence.) Persisted
     *  (AppPrefs.activeProfileId) so the selection survives a restart. */
    fun setActiveProfile(id: String) = setActiveProfile(id) {}

    private fun setActiveProfile(id: String, onOutcome: (CommandOutcome) -> Unit) {
        // Picking a profile resolves "Can't start shot" (web `selectFavorite`).
        _ui.update { it.copy(shotStartError = null) }
        machine.execute(MachineCommand.SetActiveProfile(id)) { outcome ->
            // Loaded: stamped for the library's Recent sort (#623), as web's setActive does.
            if (outcome !is CommandOutcome.Refused) library.noteProfileUsed(id)
            onOutcome(outcome)
        }
    }

    /**
     * A profile picked in Brew's picker (brew-modes §2): with a peer's pick
     * (X69), the only profile change that leaves Manual. Once the profile
     * took (on a remote, once the hub took it), the core's pick clears the
     * recipe; a refusal leaves Manual as it was. Every other profile change (a
     * bag's linked profile, the Profiles page, Quick Controls) only updates
     * the stored profile
     * and leaves Manual on, as web does (#531) and as follow_hub_profile does.
     */
    fun pickProfile(id: String) {
        val make = { setActiveProfile(id) { outcome -> if (outcome !is CommandOutcome.Refused) leaveManualFor(id) } }
        if (recipePicks.decides) pickProfileAs(coffee.crema.core.PickTarget.Profile, id, coffee.crema.core.PickOrigin.Picker, make) else make()
    }

    private fun pickProfileAs(target: coffee.crema.core.PickTarget, id: String, origin: coffee.crema.core.PickOrigin, make: () -> Unit): Boolean =
        recipePicks.pick(profileRequest(target, id, origin), profileName(id), make)

    private fun profileRequest(target: coffee.crema.core.PickTarget, id: String, origin: coffee.crema.core.PickOrigin) =
        coffee.crema.core.PickRequest(target = target, id = id, origin = origin)

    private fun profileName(id: String): String = _ui.value.profiles.firstOrNull { it.id == id }?.name.orEmpty()

    /** A profile pick took: store the core's pick, which clears the recipe. */
    private fun leaveManualFor(profileId: String) {
        val st = _ui.value
        // On a remote the hub's recipe leaves Brew; this device's own waits
        // for it to be unpaired (O1).
        if (st.mirror != null) {
            _ui.update { it.copy(mirror = it.mirror?.copy(pickedRecipe = null)) }
            return
        }
        if (st.activeRecipeId == null) return
        // A running brew keeps its recipe (§4: no row changes during one): a
        // profile that changes under it (a linked bag, a Quick Save copy, a
        // peer's edit) must not take Brew off its Manual page (REVIEW-532 M1).
        if (st.brewPickLock()?.recipesLocked == true) return
        val stored = BrewSelectionRules.pick(
            st.storedBrewSelection(),
            coffee.crema.core.BrewSelection(coffee.crema.core.BrewSelectionKind.Profile, profileId),
        )
        _ui.update { it.copy(brewLibrary = it.brewLibrary.copy(activeRecipeId = stored.activeRecipeId)) }
        recipeRun.dismissFinishedOfOther(null)
        persistPrefs()
    }

    /**
     * The core's own selection (`StoreSelection`, recipes-unified §3.6): the
     * profile of a recipe's prepared Shot step, and the recipe. Only the keys
     * are stored, as web's `adoptStored` does: the core has the profile. One
     * no longer in the library shows as no profile, never as the one before
     * it, which the DE1 doesn't hold. False, with nothing stored, when that
     * recipe has ended since: a pick made meanwhile stands.
     */
    private fun adoptStored(stored: coffee.crema.core.StoredBrewSelection): Boolean {
        val profileId = stored.activeProfileId?.takeUnless(library::profileGone)
        recipeRun.refresh()
        val run = _ui.value.recipeRun
        if (!run.armedOrLive || run.view?.recipeId != stored.activeRecipeId) return false
        _ui.update { st ->
            val at = if (st.activeProfileId == profileId) st else st.withActiveProfileId(profileId)
            at.copy(brewLibrary = at.brewLibrary.copy(activeRecipeId = stored.activeRecipeId))
        }
        persistPrefs()
        return true
    }

    /** No recipe on Brew: Espresso, the profile as it is. */
    private fun clearRecipe() {
        _ui.update { it.copy(brewLibrary = it.brewLibrary.copy(activeRecipeId = null)) }
        persistPrefs()
    }

    /**
     * Pick recipe [id] in Brew's picker (brew-modes §2): Brew turns to Manual.
     * Local to this device, except on a remote, which picks the hub's recipes
     * ([pickHubRecipe]); the profile stays for Espresso. The core's gate
     * decides ([RecipePicks]). Whether it was picked.
     */
    fun pickRecipe(id: String, origin: coffee.crema.core.PickOrigin? = coffee.crema.core.PickOrigin.Picker): Boolean {
        val st = _ui.value
        if (st.mirror != null) return pickHubRecipe(id)
        val recipe = guidedRecipe(id)
        val doc = st.brewLibrary.docRecipes.firstOrNull { it.id == id }
        if (recipe == null && doc == null) return false
        // A person's pick also sets the grinder; a select-only one (origin null) doesn't.
        val make = {
            selectRecipe(id, recipe)
            origin?.let { grinderController.applyRecipeSettings(id, guided.recipeDocJson(id), it) }
        }
        return recipePicks.pick(recipeRequest(id, origin ?: coffee.crema.core.PickOrigin.Picker), recipe?.name ?: doc?.name.orEmpty()) { make() }
    }

    /** Recipe [id]'s hand-brew form, or null when it has none. */
    private fun guidedRecipe(id: String): coffee.crema.core.BrewRecipe? = _ui.value.let { st ->
        st.builtinRecipes.firstOrNull { it.id == id } ?: st.brewRecipes.firstOrNull { it.id == id && it.deletedAt == null }
    }

    /**
     * Pick the hub's recipe [id] on this remote (#859): the hub checks it,
     * arms it and says why not. Brew shows it once the hub took it. Whether
     * it was sent.
     */
    private fun pickHubRecipe(id: String): Boolean {
        effectiveState().brewPickLock()?.let { notifyUser(it.note); return false }
        machine.execute(MachineCommand.SetActiveRecipe(id)) { outcome ->
            if (outcome is CommandOutcome.Accepted) _ui.update { it.copy(mirror = it.mirror?.copy(pickedRecipe = id)) }
        }
        return true
    }

    /** This hub's recipe fields for its remotes, or null when it runs no recipes. */
    private fun ownRecipeFields(): kotlinx.serialization.json.JsonObject? {
        if (!_ui.value.runsRecipes) return null
        return runCatching { hubRecipeFields(guided.recipes.libraryRows, bridge::recipeRelayFieldsJson) }
            .getOrElse { appendLog("Recipes for remotes failed: ${it.message}"); null }
    }

    /** [remote]'s pick of this hub's recipe [id] ([MachineActions.applyRecipePick]). */
    private fun pickRecipeFor(id: String, remote: String): RecipePick {
        val hub = deviceLabel()
        if (!_ui.value.runsRecipes) return RecipePick.refused("$hub can’t take a recipe from a remote")
        hubPickRefusal(
            id, remote, hub, guided.recipes.libraryRows,
            pick = bridge::relayRecipePickJson,
        )?.let { return RecipePick.refused(it) }
        return askedByRemote { tell ->
            // Never by the cup on the scale: whoever picked isn't at it.
            recipeRun.arm(id, startOnPour = false, tell = tell).also { armed ->
                if (armed) {
                    selectRecipe(id, _ui.value.brewRecipes.firstOrNull { it.id == id && it.deletedAt == null })
                    // A remote is the hub's remote control: its pick sets this grinder.
                    grinderController.applyRecipeSettings(id, guided.recipeDocJson(id), coffee.crema.core.PickOrigin.Relay(remote))
                }
            }
        }
    }

    /** A remote's tap on this hub's run ([MachineActions.applyRecipeTap]). */
    private fun tapRecipeFor(tap: MachineCommand.Control): RecipePick {
        val wire = coffee.crema.machine.MachineCommandCodec.encode(tap)
        if (wire == null || !_ui.value.runsRecipes) return RecipePick.refused("${deviceLabel()} can’t take a recipe from a remote")
        return askedByRemote(said = relayedTapSaid(tap, _ui.value.recipeRun.view)) { tell ->
            recipeRun.relayedTap(wire.method, wire.args, tell)
        }
    }

    /** Ask the recipe route what a remote asked ([ask]: whether it was done); its answer is the core's. */
    private fun askedByRemote(said: String? = null, ask: suspend (tell: (String) -> Unit) -> Boolean): RecipePick {
        val answer = viewModelScope.async {
            var why: String? = null
            if (ask { why = it }) CommandOutcome.Accepted else CommandOutcome.Refused(why ?: HUB_RECIPE_BUSY)
        }
        return RecipePick(answer, said)
    }

    /** Make [id] Brew's recipe; [recipe] is its hand-brew form, when it has one. */
    private fun selectRecipe(id: String, recipe: coffee.crema.core.BrewRecipe?) {
        val stored = BrewSelectionRules.pick(
            _ui.value.storedBrewSelection(),
            coffee.crema.core.BrewSelection(coffee.crema.core.BrewSelectionKind.Recipe, id),
        )
        _ui.update { it.copy(brewLibrary = it.brewLibrary.copy(activeRecipeId = stored.activeRecipeId)) }
        recipeRun.dismissFinishedOfOther(id)
        // A hand brew's method opens on it from the pick; any other recipe is recent once made ([recipeStart]).
        if (recipe != null) guided.setDefaultBrewRecipe(recipe)
        persistPrefs()
    }

    // ── Library delegates (see [LibraryController]) ──────────────────────────
    // Thin pass-throughs so screens keep calling the same VM API.

    /** Toggle a profile's Favorites star (custom JSON patch / pinned-ids set). */
    fun togglePinProfile(id: String) = library.togglePinProfile(id)

    /** Quick Controls' Save, each changed part to its owner ([LibraryController.quickSave]): here, or on a remote
     *  sent to the hub, which saves to its own bag, recipe and profile (#488, review F8). [toProfile]: "Save to profile instead…";
     *  not so with a [copyName]: a built-in recipe's copy (#1215). */
    fun quickSave(copyName: String? = null, asNew: Boolean = false, toProfile: Boolean = copyName != null) =
        machine.execute(MachineCommand.QuickSave(copyName, asNew, toProfile))

    /** [quickSave] with the name [asked] for. */
    fun quickSave(copyName: String?, asked: QuickSavePrompt?) =
        quickSave(copyName, asNew = asked == QuickSavePrompt.AsNew, toProfile = asked != null && asked != QuickSavePrompt.RecipeCopy)

    /** What the Done line's Save writes to the recipe (#1494): the cup that was made. Null for a profile's line. */
    fun doneSave(): coffee.crema.core.QuickSaveRecipe? = if (_ui.value.mirror == null) recipeRun.recipeToSave(done = true) else null

    /** Save [doneSave], a built-in's as a copy called [copyName]. */
    fun saveDone(copyName: String? = null) {
        if (doneSave() == null) return notifyUser("Nothing to save")
        viewModelScope.launch {
            val outcome = library.quickSave(copyName, toProfile = false, done = true)
            if (outcome is CommandOutcome.Refused) notifyUser(outcome.reason)
        }
    }

    /** Undo the in-place Quick Controls Save [seq]. */
    fun undoQuickSave(seq: Long) {
        viewModelScope.launch { library.undoQuickSave(seq) }
    }

    // ── Grinders and bag grinds (#488) ────────────────────────────────────────

    /** Add a grinder from the type-or-pick box: a catalogue entry or a typed name (an archived match comes back). */
    fun addGrinder(name: String, catalogueId: String? = null): coffee.crema.core.Grinder? = library.addGrinder(name, catalogueId)

    /** "Add another" on an Add that found the model already yours (#488 follow-up 18). */
    fun addAnotherGrinder(seq: Long): coffee.crema.core.Grinder? = library.addAnotherGrinder(seq)

    /** The "Add another" offer [seq] went without the action. */
    fun consumeAddAnotherOffer(seq: Long) = library.consumeAddAnotherOffer(seq)

    /** Add (or bring back) a grinder and make it Brew's: the Brew picker's Add. */
    fun addAndSelectGrinder(name: String, catalogueId: String? = null) {
        val g = library.addGrinder(name, catalogueId) ?: return
        setActiveGrinder(g.id)
    }

    /** The grinder a type-or-pick box pick stands for: added, brought back or as it is. */
    fun resolveGrinderPick(pick: GrinderPick): coffee.crema.core.Grinder? = when (pick) {
        is GrinderPick.Owned -> _ui.value.liveGrinders.firstOrNull { it.id == pick.id }
        is GrinderPick.Catalogue -> library.addGrinder("", pick.id)
        is GrinderPick.Archived -> {
            library.restoreGrinder(pick.id)
            _ui.value.liveGrinders.firstOrNull { it.id == pick.id }
        }
        is GrinderPick.Create -> library.addGrinder(pick.name, null)
    }

    /** The bag editor's "Add a grinder": staged in its draft, stored only on Save (FINAL S7). */
    fun stageGrinderPick(pick: GrinderPick, staged: List<coffee.crema.core.Grinder>): coffee.crema.core.StagedGrinderPick? =
        library.stageGrinderPick(pick, staged)

    /** The bag editor's Save of the grinders it staged, after the bag itself is saved. */
    fun saveStagedGrinders(beanId: String, staged: List<coffee.crema.core.Grinder>) = library.saveStagedGrinders(beanId, staged)

    /** Open Devices on [tab] ("scale" | "grinder"); the caller navigates to it. */
    fun openDevicesTab(tab: String) = _ui.update { it.copy(devicesTab = tab) }

    /** Devices → Grinder "Remove": archive it; the active one is cleared. */
    fun archiveGrinder(id: String) = library.archiveGrinder(id)

    /** Devices → Grinder "Archived" → Restore. */
    fun restoreGrinder(id: String) = library.restoreGrinder(id)

    /** Devices → Grinder edit's Save; false when refused (an unusable scale, no name). */
    fun saveGrinderEdit(base: coffee.crema.core.Grinder, edited: coffee.crema.core.Grinder): Boolean = library.saveGrinderEdit(base, edited)

    /** A bag's newest grind per grinder, from this device's history (pickers' "last shot …"). */
    fun lastGrindsForBag(beanId: String): List<coffee.crema.core.LastGrind> = library.lastGrindsForBag(beanId)

    /** Undo a bag selection's one change (review F6). */
    fun undoBagSelection(seq: Long) = library.undoBagSelection(seq)

    /** The bag selection message went without Undo. */
    fun consumeBagSelectUndo(seq: Long) = library.consumeBagSelectUndo(seq)

    /** The Save [seq]'s Undo message went: the save stands. */
    fun consumeQuickSaveUndo(seq: Long) = library.consumeQuickSaveUndo(seq)

    /** Open an existing saved (custom) profile in the editor, from [origin] (#646). */
    fun startEditProfile(id: String, origin: coffee.crema.core.SaveOrigin) = library.startEditProfile(id, origin)

    /** Begin a brand-new custom profile draft seeded from the brew defaults, from [origin] (#646). */
    fun startNewProfile(origin: coffee.crema.core.SaveOrigin) = library.startNewProfile(origin)

    /** Duplicate any profile into a fresh custom draft and open the editor, from [origin] (#646). */
    fun duplicateProfile(id: String, origin: coffee.crema.core.SaveOrigin) = library.duplicateProfile(id, origin)

    /** The editor's own Duplicate: the copy keeps where the editor was opened from. */
    fun duplicateInEditor(id: String) = library.duplicateProfile(id, library.editorOrigin)

    /**
     * An explicit profile load (Profiles "Load", History "Load profile only",
     * "Load now"; #650): refused with the pick lock's note while a shot or a
     * guided brew holds the profile, as Brew's picker is (the core's
     * `profile_load_verdict`). True when the load went ahead.
     */
    fun loadProfile(id: String): Boolean {
        // The core's gate decides, and a load ends a run between steps (§3.4).
        if (recipePicks.decides) {
            return pickProfileAs(coffee.crema.core.PickTarget.LibraryLoad, id, coffee.crema.core.PickOrigin.ProfilesLoad) { setActiveProfile(id) }
        }
        val verdict = effectiveState().profileLoadVerdict()
        if (!verdict.load) {
            verdict.message?.let { notifyUser(it) }
            return false
        }
        setActiveProfile(id)
        return true
    }

    /** "Load now" on the saved-profile message [seq]: the verdict-checked load. */
    fun loadNow(seq: Long) {
        val offer = _ui.value.loadNowOffer?.takeIf { it.seq == seq } ?: return
        _ui.update { it.copy(loadNowOffer = null) }
        if (offer.recipeId != null) pickRecipe(offer.recipeId, origin = null) else loadProfile(offer.profileId)
    }

    /** The "Load now" message [seq] went without its action. */
    fun consumeLoadNowOffer(seq: Long) {
        _ui.update { st -> if (st.loadNowOffer?.seq == seq) st.copy(loadNowOffer = null) else st }
    }

    /** Save the editor's non-curve edits (upsert into the custom store). */
    fun saveProfile(
        id: String,
        name: String,
        roast: String?,
        tags: List<String>,
        pinned: Boolean,
        notes: String,
        author: String,
        beverageType: String?,
        dose: Float,
        yieldOut: Float,
        brewTemp: Float,
        maxTotalVolumeMl: Int,
        preinfuseStepCount: Int,
        tankTemperatureC: Float,
        segments: List<SegmentEdit>,
        targetRatio: Float? = null,
        yieldModeEdited: Boolean = false,
    ) = library.saveProfile(
        id, name, roast, tags, pinned, notes, author, beverageType, dose, yieldOut,
        brewTemp, maxTotalVolumeMl, preinfuseStepCount, tankTemperatureC, segments,
        targetRatio, yieldModeEdited,
    )

    /** The editor's segments after its Brew temp field moved to [target]: every
     *  step shifted by the core (Decenza `applyTemperatureToProfile`). */
    fun editorBrewTemp(id: String, segments: List<SegmentEdit>, target: Double): List<SegmentEdit> =
        library.editorBrewTemp(id, segments, target)

    /** The editor's Brew temp field range — the core's per-profile range (F6). */
    fun editorBrewTempRange(id: String, segments: List<SegmentEdit>): Pair<Double, Double>? =
        library.editorBrewTempRange(id, segments)

    /** Close the editor without saving (discards any new / duplicated draft). */
    fun cancelProfileEdit() = library.cancelProfileEdit()

    /** Delete a custom profile (no-op for built-ins). */
    fun deleteProfile(id: String) = library.deleteProfile(id)

    /** Archive (hide) a built-in profile from the active grid. */
    fun archiveBuiltinProfile(id: String) = library.archiveBuiltinProfile(id)

    /** Restore a hidden built-in profile back to the active grid. */
    fun unarchiveBuiltinProfile(id: String) = library.unarchiveBuiltinProfile(id)

    /** Share a profile as the core's community-v2 `.json` profile file. */
    fun profileFile(id: String): Pair<String, String>? = library.profileFile(id)
    fun undoHideProfile(seq: Long) = library.undoHideProfile(seq)
    fun consumeHideUndo(seq: Long) = library.consumeHideUndo(seq)

    /** Export a stored shot as JSON via the system share sheet. */
    suspend fun shotFile(id: String): Pair<String, String>? = library.shotFile(id)
    fun shareShot(id: String) = library.shareShot(id)
    fun hasShotCapture(id: String): Boolean = library.hasShotCapture(id)
    suspend fun shotCaptureFile(id: String): Pair<String, String>? = library.shotCaptureFile(id)
    /** "Replayable captures (.zip)": whether there's anything to save (it says so when not). */
    suspend fun hasShotCaptures(): Boolean = library.hasShotCaptures()

    /** Zip every capture straight into the picked [uri]. */
    fun exportShotCaptures(uri: android.net.Uri) = library.exportShotCaptures(uri)

    /** The save picker's file name for the bean library in [format], or null when there's nothing to export. */
    fun beansArchiveFileName(format: coffee.crema.core.ArchiveFormat): String? = library.beansArchiveFileName(format)

    /** Write the bean library in [format] (the core's archive plan, #612, #613) to the picked [uri]. */
    fun exportBeansArchive(uri: android.net.Uri, format: coffee.crema.core.ArchiveFormat) = library.exportBeansArchive(uri, format)

    /** The bean library in [format] as zip bytes, or null after saying why. */
    suspend fun beansArchiveBytes(format: coffee.crema.core.ArchiveFormat): ByteArray? = library.beansArchiveBytes(format)

    /** Shots as Crema JSON — all (ids null) or only the given ids — each read whole first (#310 P4a). */
    suspend fun shotsJson(ids: List<String>?, community: Boolean = false): String? = library.shotsJson(ids, community)

    /**
     * The shot [id] whole, its curve, recipe and brew series (#310 P4a
     * `loadShot`): what a detail, a compare or the last-shot card draws. Null
     * when it isn't in history or can't be read just now.
     */
    suspend fun loadShot(id: String): StoredShot? = library.loadShotOrNull(id)

    /** The core's shot-quality analysis over a shot loaded whole (review #39). */
    fun analyzeShotQuality(shot: StoredShot): ShotQualityReport? = library.analyzeShotQuality(shot)
    fun shotSteps(shot: StoredShot): List<coffee.crema.core.ShotStep> = library.shotSteps(shot)
    fun pourAverages(shot: StoredShot): coffee.crema.core.PourAverages? = library.pourAverages(shot)

    /** All profiles (built-ins + customs) as the core's `.jsonl` profile file, or null when empty. */
    fun allProfilesFile(): String? = library.allProfilesFile()

    /** Write export [text] to a SAF document Uri (large-payload safe). */
    fun writeTextToUri(uri: Uri, text: String) = library.writeTextToUri(uri, text)

    /** Copy a built backup [file] to a SAF document Uri, then remove it. */
    fun writeFileToUri(uri: Uri, file: java.io.File) = library.writeFileToUri(uri, file)

    /** Import profiles (Crema / community-v2 / legacy .tcl, via the core). */
    fun importProfiles(uri: Uri) = library.importProfiles(uri)

    /** Import shots from a Crema / de1app / legacy export. */
    fun importShots(uri: Uri) = library.importShots(uri)

    /** Build the `.crema.zip` into a temporary file, line by line (#310 P2a),
     *  or null + a notice. Suspends: the build runs off the main thread. */
    suspend fun buildBackupZipFile(): java.io.File? = library.buildBackupZipFile()

    /** Stop the [kind] backup being built, keeping nothing. */
    fun cancelBackup(kind: BackupKind) = library.cancelBackup(kind)

    /** Done with a built backup's temporary file without saving it. */
    fun releaseBackupFile(file: java.io.File) = coffee.crema.ui.releaseBackupFile(file)

    /** [buildBackupZipFile] read into memory, and the file removed: for tests,
     *  which restore what they back up. The app never holds a backup whole. */
    @androidx.annotation.VisibleForTesting
    suspend fun buildBackupZipBytes(): ByteArray? =
        buildBackupZipFile()?.let { f -> try { f.readBytes() } finally { releaseBackupFile(f) } }

    /** A suggested filename for the SAF create-document picker. */
    fun backupFileName(): String = library.backupFileName()

    // ── Restore through the core's plan (restore-safety PR7a) ──────────────


    /** Test seam: [LibraryController.beforeRestoreRemove]. */
    internal var beforeRestoreRemove: (suspend () -> Unit)?
        get() = library.beforeRestoreRemove
        set(value) { library.beforeRestoreRemove = value }

    /** Test seam: runs as a confirmed restore starts, before its step 0 re-plan. */
    @Volatile internal var beforeRestoreRun: (suspend () -> Unit)? = null

    /** Test seam: runs before a pick's first plan and before the report's bring-back re-plan. */
    @Volatile internal var beforeRestorePlan: (suspend () -> Unit)? = null

    /** Test seam: [LibraryController.afterRestoreSeries]. */
    internal var afterRestoreSeries: (suspend () -> Unit)?
        get() = library.afterRestoreSeries
        set(value) { library.afterRestoreSeries = value }

    /** `idle | running | leftover`: what auto-backup, sync and a flash start read. */
    fun restoreState(): coffee.crema.restore.RestoreState = restoreEngine.state()

    /** A backup picked and planned, waiting on the report. */
    private class PendingRestore(
        val prepared: coffee.crema.restore.PreparedBackup,
        var records: coffee.crema.restore.RestoreRecords,
        val kind: coffee.crema.restore.RestoreKind,
        var plan: coffee.crema.core.RestorePlan,
        var revive: Boolean = false,
        /** The Drive file it came from, if any: the pre-damage pin reads it. */
        val from: coffee.crema.drive.DriveBackupRow? = null,
        /** The shots [records] holds: those the plan read for could write. */
        var recordShots: Set<String> = coffee.crema.restore.RestoreRecords.shotsTheRunWrites(plan),
        /** Its pick's stage (its photos, and its incoming copy): its own, held while the report is open. */
        val stage: java.io.File? = null,
        /** Which pick it is, in the order picks start: a newer pick wins (#413). */
        val pick: Int = 0,
        /** Shots in the backup deleted here, from the plan without bringing them back: the checkbox's count. */
        var deletedHere: Int = 0,
    )

    /** Picks started so far, Main thread only (#413). */
    private var picks = 0

    /** Picks whose run is under way, Main thread only (#413). */
    private val picksRunning = HashSet<Int>()

    /** Test seam: a confirmed restore is still running (its singletons save last). */
    @androidx.annotation.VisibleForTesting
    internal val restoreRunning: Boolean get() = picksRunning.isNotEmpty()

    /**
     * Whether a newer pick has taken over from [pending] (#413, #425): its
     * report is open, or it's running. One still being read has not: it may
     * yet be refused, and if it isn't, its report replaces this one's then.
     * A newer pick that was refused, dismissed or has finished has not either.
     */
    private fun overtaken(pending: PendingRestore): Boolean =
        (pendingRestore?.pick ?: 0) > pending.pick || picksRunning.any { it > pending.pick }

    private var pendingRestore: PendingRestore? = null
        set(value) {
            if (value === field) return
            value?.stage?.let(::holdStage)
            field?.stage?.let(::releaseStage)
            field = value
        }

    /**
     * Each prepare stages its photos in a directory of its own, so a second
     * pick while a report is open or a restore runs can't clear the first's
     * (REVIEW-395 nit 4). A stage is deleted when nothing holds it: its
     * prepare, the open report, or its run. The counts are Main thread only;
     * the deletes run on [stageCleanup].
     */
    private val stageHolds = HashMap<java.io.File, Int>()

    /**
     * Stage deletes, one at a time on IO. A released stage, still on disk
     * while its delete waits, is an orphan to the next prepare's sweep, and
     * prepares close together each sweep the same orphans: run at once, those
     * deletes walked one tree together (CI run 47668765610). In order, a later
     * delete finds the tree gone; [coffee.crema.restore.deleteTree] doesn't
     * throw if one vanishes anyway.
     */
    private val stageCleanup = Dispatchers.IO.limitedParallelism(1)

    private fun holdStage(stage: java.io.File) {
        stageHolds[stage] = (stageHolds[stage] ?: 0) + 1
    }

    private fun releaseStage(stage: java.io.File) {
        val n = (stageHolds[stage] ?: return) - 1
        if (n > 0) {
            stageHolds[stage] = n
        } else {
            stageHolds.remove(stage)
            viewModelScope.launch(stageCleanup) { coffee.crema.restore.deleteTree(stage) }
        }
    }

    /**
     * A new stage, held once; any other stage nothing holds (one a kill left)
     * goes. Listed, made and held in one Main-thread step, so another prepare
     * never sees it unheld and takes it for an orphan; only the deletes run on
     * [stageCleanup]. Internal for tests.
     */
    internal fun newRestoreStage(): java.io.File {
        val root = restoreStageRoot().apply { mkdirs() }
        val leftovers = restoreLeftovers()
        val stage = java.nio.file.Files.createTempDirectory(root.toPath(), "stage-").toFile()
        holdStage(stage)
        viewModelScope.launch(stageCleanup) { leftovers.forEach { coffee.crema.restore.deleteTree(it) } }
        return stage
    }

    /**
     * What earlier restores left, a killed app's or an ended ViewModel's: every
     * stage nothing here holds, and every Drive download not made here. Main
     * thread, with [stageHolds]: a stage made after this isn't in it.
     */
    private fun restoreLeftovers(): List<java.io.File> {
        val cache = getApplication<Application>().cacheDir
        val stages = restoreStageRoot().listFiles()?.filter { it !in stageHolds }.orEmpty()
        val downloads = cache.listFiles { f -> f.name.startsWith(DRIVE_DOWNLOAD_PREFIX) && f !in driveDownloads }.orEmpty()
        // Before #410 the stage was in the cache, which the system may clear while a report waits;
        // before #413 every pick of a source shared one incoming file there.
        val old = listOf(java.io.File(cache, "restore-photos"), java.io.File(cache, "restore-picked.crema"), java.io.File(cache, "restore-drive.crema"))
        return stages + downloads + old
    }

    /** Delete [leftovers] ([restoreLeftovers]): the names of those that stayed.
     *  A function of its own: with this `withContext` inside [eraseOne], Kotlin 2.5.0 made that
     *  one a tail call and its suspended steps answered Unit, so the erase stopped partway. */
    private suspend fun eraseRestoreLeftovers(leftovers: List<java.io.File>): List<String> = withContext(stageCleanup) {
        leftovers.filterNot { coffee.crema.restore.deleteTree(it) }.map { it.name }
    }

    /** This ViewModel's Drive downloads: each goes with its own pick. */
    private val driveDownloads: MutableSet<java.io.File> = java.util.concurrent.ConcurrentHashMap.newKeySet()

    private fun kindOf(mode: RestoreMode) =
        if (mode == RestoreMode.WIPE) coffee.crema.restore.RestoreKind.REPLACE else coffee.crema.restore.RestoreKind.MERGE

    /** Restore a `crema-backup` bundle from a SAF [uri]: read, plan, then the report. */
    fun restoreBackup(uri: Uri, mode: RestoreMode) {
        val name = uri.lastPathSegment ?: "the backup"
        startRestoreFrom(name, mode, null) { stage ->
            // Copied to a file a piece at a time, then read the same way (#310 P2a-b).
            // Into this pick's stage: a second pick can't write over it (#413).
            val file = try {
                getApplication<Application>().contentResolver.openInputStream(uri)?.use {
                    coffee.crema.restore.copyBackupTo(it, incomingIn(stage))
                }
            } catch (e: coffee.crema.restore.BackupReadException) {
                throw IncomingUnread("Restore failed: ${e.message}")
            } catch (e: Exception) {
                throw IncomingUnread("Restore failed — couldn't read that file.")
            } ?: throw IncomingUnread("Restore failed — couldn't read that file.")
            coffee.crema.restore.prepareBackupFile(file, name, photosIn(stage))
        }
    }

    /** A picked file that couldn't be copied in: [message] is the user's. */
    private class IncomingUnread(message: String) : Exception(message)

    /**
     * Where a pick's backup waits for its restore: a file of its own in its
     * stage, deleted with the stage, so a second pick never writes over the
     * first's while its report is open or it runs (#413).
     */
    private fun incomingIn(stage: java.io.File) = java.io.File(stage, "incoming.crema")

    /** Where a pick's photos are staged: beside its incoming copy, as the reader clears its directory. */
    private fun photosIn(stage: java.io.File) = java.io.File(stage, "photos")

    /** A Drive download's file: one per download, moved into its pick's stage ([startRestoreFile] with `adopt`). */
    private fun newDriveDownload(): java.io.File {
        // Listed before it exists, so another pick never takes it for a leftover.
        val file = java.io.File(getApplication<Application>().cacheDir, "$DRIVE_DOWNLOAD_PREFIX${java.util.UUID.randomUUID()}.crema")
        driveDownloads += file
        return file
    }

    /** Not the cache: the system may clear that while a report waits, and the run would stop at its photos. */
    private fun restoreStageRoot() = java.io.File(getApplication<Application>().noBackupFilesDir, "restore-photos")

    /** [startRestoreFile] for bytes already in memory. */
    fun startRestore(bytes: ByteArray, name: String, mode: RestoreMode, from: coffee.crema.drive.DriveBackupRow? = null) =
        startRestoreFrom(name, mode, from) { stage -> coffee.crema.restore.prepareBackup(bytes, name, photosIn(stage)) }

    /**
     * Plan a restore of the backup in [file], read a piece at a time: a refusal
     * says why; a clean Merge runs at once; anything else opens the report,
     * which Replace gates behind Type ERASE. With [adopt], [file] is this
     * pick's own (a Drive download): it moves into the pick's stage and goes
     * with it (#413).
     */
    fun startRestoreFile(
        file: java.io.File,
        name: String,
        mode: RestoreMode,
        from: coffee.crema.drive.DriveBackupRow? = null,
        adopt: Boolean = false,
    ) {
        // This pick's own from here on, never a leftover.
        if (adopt) driveDownloads += file
        startRestoreFrom(name, mode, from, abandon = { if (adopt) file.delete() }) { stage ->
            val read = if (adopt) incomingIn(stage).also { dest -> adoptDownload(file, dest) } else file
            coffee.crema.restore.prepareBackupFile(read, name, photosIn(stage))
        }
    }

    /**
     * Plan [prepare]'s backup in a stage of its own, then run it or open its
     * report. [abandon] runs if no stage can be made, so nothing [prepare]
     * would own is left behind (#425).
     */
    private fun startRestoreFrom(
        name: String,
        mode: RestoreMode,
        from: coffee.crema.drive.DriveBackupRow?,
        abandon: () -> Unit = {},
        prepare: (stage: java.io.File) -> coffee.crema.restore.PreparedBackup,
    ) {
        viewModelScope.launch {
            val pick = ++picks
            val stage = runCatching { newRestoreStage() }
                .getOrElse {
                    runCatching(abandon)
                    notifyUser("Restore failed — couldn't make room for its photos.")
                    return@launch
                }
            try {
                val kind = kindOf(mode)
                val prepared = runCatching { withContext(Dispatchers.IO) { prepare(stage) } }
                    .getOrElse { notifyUser(if (it is IncomingUnread) it.message.orEmpty() else "Restore failed: ${it.message}"); return@launch }
                awaitStoresLoaded()
                beforeRestorePlan?.invoke()
                // The plan first: its verdict says whether this is a backup at all.
                val plan = restoreEngine.plan(prepared, kind)
                if (plan.verdict == coffee.crema.core.Verdict.Refused) {
                    notifyUser(coffee.crema.restore.refusalMessage(plan))
                    return@launch
                }
                val records = runCatching { readRecords(prepared, plan) }
                    .getOrElse { notifyUser(it.message ?: "Restore failed."); return@launch }
                val pending = PendingRestore(prepared, records, kind, plan, from = from, stage = stage, pick = pick)
                // The newest pick wins (#425): a newer pick that got to its
                // report, or is running, keeps it; this one goes with its stage.
                if (overtaken(pending)) {
                    notifyUser(OLDER_PICK)
                    return@launch
                }
                when {
                    // The plan's gate says whether to ask (#608).
                    plan.confirm is coffee.crema.core.ConfirmLevel.None -> runPending(pending)
                    else -> showReport(pending)
                }
            } finally {
                releaseStage(stage)
            }
        }
    }

    private fun showReport(pending: PendingRestore, lead: String? = null, backingUp: Boolean = false) {
        pendingRestore = pending
        if (!pending.revive) pending.deletedHere = pending.plan.shots.deletedHere.size
        val (title, message) = coffee.crema.restore.confirmText(pending.plan)
        _ui.update {
            it.copy(
                storedData = it.storedData.copy(
                    restoreReport = RestoreReportUi(
                        title = title,
                        message = listOfNotNull(lead, message, "Screensaver photos and folders are not part of backups; choose them again on another device.").joinToString(" "),
                        confirm = pending.plan.confirm,
                        bringBack = pending.deletedHere,
                        reviving = pending.revive,
                        offerBackUpFirst = pending.kind == coffee.crema.restore.RestoreKind.REPLACE,
                        backingUp = backingUp,
                    ),
                ),
            )
        }
    }

    /**
     * The report's Restore / Replace: run what it showed. A Replace waits while
     * any backup runs, its own "Back up first" or another: it would wipe what
     * that backup is reading (#608 review). The report stays open and says so.
     */
    fun confirmRestore() {
        val pending = pendingRestore ?: return
        if (pending.kind == coffee.crema.restore.RestoreKind.REPLACE) {
            val backingUp = _ui.value.restoreReport?.backingUp == true
            val busy = if (backingUp) "a backup is being made" else library.backupRunning()
            if (busy != null) {
                showReport(pending, lead = "Replace waits while $busy.", backingUp = backingUp)
                return
            }
        }
        _ui.update { it.copy(storedData = it.storedData.copy(restoreReport = null)) }
        viewModelScope.launch { runPending(pending) }
    }

    /** Replace's file backup waits for the save picker's answer here. */
    @Volatile private var restoreSaveReply: kotlinx.coroutines.CompletableDeferred<Uri?>? = null

    /**
     * The report's "Back up first" (#608): to Drive when it's connected, else a
     * `.crema.zip` through the save picker. It runs in the VM's scope, so
     * closing the picker or the dialog cancels nothing. The report stays open,
     * its Replace disarmed, until it's done, then says how it went, so no one
     * types ERASE thinking they have a backup they don't.
     */
    fun restoreBackUpFirst(toDrive: Boolean = drive.state.value.connected) = backUpThen(toDrive, replace = false)

    /**
     * The report's "Back up, then replace" (X44): Back up first chosen inside
     * the one dialog, the word typed. The backup runs as [restoreBackUpFirst]'s
     * does; only a backup that was saved goes on to the Replace. One that
     * wasn't comes back to the report, saying so, and replaces nothing.
     */
    fun restoreBackUpThenReplace(toDrive: Boolean = drive.state.value.connected) = backUpThen(toDrive, replace = true)

    private fun backUpThen(toDrive: Boolean, replace: Boolean) {
        val pending = pendingRestore ?: return
        if (_ui.value.restoreReport?.backingUp != false) return
        _ui.update { it.copy(storedData = it.storedData.copy(restoreReport = it.restoreReport?.copy(backingUp = true))) }
        viewModelScope.launch {
            val (saved, line) = try {
                backUpBeforeRestore(toDrive) { pendingRestore === pending && _ui.value.restoreReport != null }
            } catch (c: kotlinx.coroutines.CancellationException) {
                throw c
            } catch (e: Exception) {
                appendLog("Back up first failed: ${e.message}")
                false to "The backup failed, so nothing was saved."
            } finally {
                restoreSaveReply = null
                _ui.update { it.copy(storedData = it.storedData.copy(restoreSave = null)) }
            }
            // Only the report still open says it; one dismissed or replaced has had its notices.
            if (pendingRestore !== pending || _ui.value.restoreReport == null) return@launch
            showReport(pending, lead = line)
            if (replace && saved) confirmRestore()
        }
    }

    /** The save picker's answer for Replace's file backup: where to write it, or null when dismissed. */
    fun restoreSaved(uri: Uri?) {
        restoreSaveReply?.complete(uri)
    }

    /** The save picker couldn't open (no app handles it): the backup ends with a line, and Replace is armed again (#680). */
    fun restoreSavePickerFailed() {
        restoreSavePickerFailed = true
        restoreSaveReply?.complete(null)
    }

    @Volatile private var restoreSavePickerFailed = false

    /**
     * [restoreBackUpFirst]'s backup: the line the report leads with. A report
     * dismissed while the file backup builds ([reportOpen] false) opens no
     * save picker afterwards: nothing is waiting for it (#680).
     */
    private suspend fun backUpBeforeRestore(toDrive: Boolean, reportOpen: () -> Boolean): Pair<Boolean, String> {
        if (toDrive) {
            return if (drive.backupNowAwait() != null) true to "Backed up to Google Drive."
            else false to "The Drive backup didn't finish, so nothing was saved there."
        }
        val zip = library.buildBackupZip(BackupKind.FILE) ?: return false to "No backup was made, so nothing was saved."
        if (!reportOpen()) {
            coffee.crema.ui.releaseBackupFile(zip.file)
            return false to "No backup was made, so nothing was saved."
        }
        restoreSavePickerFailed = false
        val reply = kotlinx.coroutines.CompletableDeferred<Uri?>().also { restoreSaveReply = it }
        _ui.update { it.copy(storedData = it.storedData.copy(restoreSave = library.backupFileName())) }
        val uri = try {
            reply.await()
        } finally {
            _ui.update { it.copy(storedData = it.storedData.copy(restoreSave = null)) }
        }
        if (uri == null) {
            coffee.crema.ui.releaseBackupFile(zip.file)
            if (restoreSavePickerFailed) return false to "The save picker couldn't open, so nothing was saved."
            return false to "The backup wasn't saved: the save picker was closed."
        }
        if (!library.saveBackupFile(uri, zip.file)) return false to "The backup couldn't be written, so nothing was saved."
        return true to "Backed up to a file."
    }

    /** The report's "Also bring back N shots" checkbox, ticked: its numbers follow first. */
    fun restoreBringBack() {
        bringBack()
    }

    /** The checkbox, unticked: back to the plan that leaves them deleted. */
    fun restoreKeepDeleted() {
        bringBack(revive = false)
    }

    /** [restoreBringBack]'s re-plan, as a job: internal for tests. */
    internal fun bringBack(revive: Boolean = true): kotlinx.coroutines.Job? {
        val pending = pendingRestore ?: return null
        return viewModelScope.launch {
            beforeRestorePlan?.invoke()
            val plan = restoreEngine.plan(pending.prepared, pending.kind, reviveDeleted = revive)
            // Its report may have gone while that planned (#425): replaced by a
            // newer pick's, dismissed (its stage released), or confirmed. Only
            // the report still open shows the new numbers.
            if (pendingRestore !== pending || _ui.value.restoreReport == null) return@launch
            pending.revive = revive
            pending.plan = plan
            showReport(pending)
        }
    }

    /** The interrupted-restore notice's Dismiss: its marker finishes, so its deletes still run. */
    fun dismissInterruptedRestore() {
        _ui.update { it.copy(storedData = it.storedData.copy(interruptedRestore = null)) }
        viewModelScope.launch { restoreEngine.dismissLeftover() }
    }

    /** The notice's Later: hidden until the next launch, the marker kept. */
    fun laterInterruptedRestore() = _ui.update { it.copy(storedData = it.storedData.copy(interruptedRestore = null)) }

    /** The report was dismissed: nothing runs. */
    fun dismissRestore() {
        pendingRestore = null
        _ui.update { it.copy(storedData = it.storedData.copy(restoreReport = null)) }
    }

    /**
     * A restore plans against loaded stores: one picked while they load (or
     * while an erase another ViewModel still runs holds the loads back,
     * review-947 follow-up 1) waits for them instead of refusing.
     */
    private suspend fun awaitStoresLoaded() {
        startupLoad.join()
        historyLoad.join()
    }

    /** The records a run of [plan] needs, read off the main thread. */
    private suspend fun readRecords(prepared: coffee.crema.restore.PreparedBackup, plan: coffee.crema.core.RestorePlan) =
        withContext(Dispatchers.IO) {
            coffee.crema.restore.RestoreRecords.read(
                prepared, json, System.currentTimeMillis(), coffee.crema.restore.RestoreRecords.shotsTheRunWrites(plan),
            )
        }

    private suspend fun runPending(pending: PendingRestore) {
        // Its staged photos stay while it runs, whatever another prepare does.
        pending.stage?.let(::holdStage)
        picksRunning += pending.pick
        try {
            // Never beside an erase, even one an earlier ViewModel still runs:
            // it would delete what this restores (review-947 follow-up 1).
            coffee.crema.persist.StoreLock.mutex.withLock { runPendingHeld(pending) }
        } finally {
            picksRunning -= pending.pick
            pending.stage?.let(::releaseStage)
        }
        finishOwedRestoreDeletes()
    }

    /**
     * Deletes a finished restore still owes stay named in its marker while a
     * recipe capture waits: they never wait for it holding the store lock,
     * which the capture's delivery needs (#1047 review 2). Once it has
     * landed, they run, under the lock again.
     */
    private fun finishOwedRestoreDeletes() {
        if (!restoreEngine.owesDeletes()) return
        restoreDeletesOwed = viewModelScope.launch {
            library.awaitRecipeCaptureDelivered()
            coffee.crema.persist.StoreLock.mutex.withLock { restoreEngine.checkAtBoot() }
        }
    }

    /** The retry [finishOwedRestoreDeletes] started, for tests. */
    @Volatile internal var restoreDeletesOwed: Job? = null

    private suspend fun runPendingHeld(pending: PendingRestore) {
        // A plan that changed since the records were read may name other shots.
        val want = coffee.crema.restore.RestoreRecords.shotsTheRunWrites(pending.plan)
        if (want != pending.recordShots) {
            pending.records = runCatching { readRecords(pending.prepared, pending.plan) }
                .getOrElse { dropPending(pending); notifyUser(it.message ?: "Restore failed."); return }
            pending.recordShots = want
        }
        beforeRestoreRun?.invoke()
        val outcome = restoreEngine.run(pending.prepared, pending.kind, pending.records, pending.revive, expected = pending.plan)
        if (outcome is coffee.crema.restore.RestoreOutcome.BackupRunning) {
            // A backup started between the report's check and the run (#680):
            // the report stays, as when Replace is pressed during one.
            showReport(pending, lead = coffee.crema.restore.outcomeMessage(outcome))
            return
        }
        if (outcome is coffee.crema.restore.RestoreOutcome.Changed) {
            // The newest pick wins (#413): a re-report for an older pick never
            // replaces a newer one. Its report goes, and its stage with it.
            if (overtaken(pending)) {
                dropPending(pending)
                notifyUser(PICK_AGAIN)
                return
            }
            pending.plan = outcome.plan
            showReport(pending, lead = coffee.crema.restore.outcomeMessage(outcome))
            return
        }
        dropPending(pending)
        // Only a finished restore can end the pre-damage pin's hold, and only one
        // that dealt with the damage (REVIEW-366, REVIEW-370).
        if (outcome is coffee.crema.restore.RestoreOutcome.Done) {
            drive.restoreCompleted(coffee.crema.restore.writtenStores(outcome.plan, outcome.singletonsSkipped), pending.from)
            // Restored bags from an app before #488 get their saved grinds.
            library.migrateGrinderLibrary()
        }
        val held = coffee.crema.ui.heldSharingNotice(library.restoreHeldSharing)
        notifyUser(coffee.crema.restore.outcomeMessage(outcome) + (held?.let { " $it" } ?: ""))
        // The backup's webhook settings wait for the user's OK (#661).
        library.takeRestoreHeldWebhook()?.let { _restoreWebhookHold.value = it }
    }

    private val _restoreWebhookHold = MutableStateFlow<coffee.crema.core.HeldWebhook?>(null)

    /** A restored backup's webhook settings, waiting for the user's OK (#661), or null. */
    val restoreWebhookHold: StateFlow<coffee.crema.core.HeldWebhook?> = _restoreWebhookHold.asStateFlow()

    /** The user OK'd the restored backup's webhook settings: apply them. */
    fun applyRestoreWebhook() {
        val held = _restoreWebhookHold.getAndUpdate { null } ?: return
        settings.applyHeldWebhook(held)
    }

    /** The user kept this device's webhook settings: drop the held ones. */
    fun keepRestoreWebhook() {
        _restoreWebhookHold.value = null
    }

    /** [pending] is done with: unless another report has replaced it, nothing is pending now. */
    private fun dropPending(pending: PendingRestore) {
        if (pendingRestore === pending) pendingRestore = null
    }

    /** A restore's settings, awaited: the live UI, the core, the machine's registers, then the file. */
    private suspend fun restoreSettingsNow(p: AppPrefs): Boolean {
        settings.restoreValues(p)
        machineConfig.pushCoreInputs(effectiveState())
        session.seedMachineSettings(onReady = false)
        return settings.persistRestoredPrefs()
    }

    /** Apply a backup from raw bytes, confirming whatever its plan allows: tests only. */
    internal suspend fun restoreBackupBytes(bytes: ByteArray, mode: RestoreMode) {
        val kind = kindOf(mode)
        val stage = newRestoreStage()
        try {
            val prepared = coffee.crema.restore.prepareBackup(bytes, "a backup", photosIn(stage))
            awaitStoresLoaded()
            val plan = restoreEngine.plan(prepared, kind)
            if (plan.verdict == coffee.crema.core.Verdict.Refused) {
                notifyUser(coffee.crema.restore.refusalMessage(plan))
                return
            }
            // In memory and test-only: read here, so the run starts before this suspends.
            val records = coffee.crema.restore.RestoreRecords.read(
                prepared, json, System.currentTimeMillis(), coffee.crema.restore.RestoreRecords.shotsTheRunWrites(plan),
            )
            runPending(PendingRestore(prepared, records, kind, plan, stage = stage, pick = ++picks))
        } finally {
            releaseStage(stage)
        }
    }

    /** [restoreBackupBytes] for a bundle's raw text: tests only, as it confirms its own plan. */
    internal fun restoreBackupFromText(text: String, mode: RestoreMode) {
        viewModelScope.launch { restoreBackupBytes(text.toByteArray(Charsets.UTF_8), mode) }
    }

    /**
     * Remove a stored shot from the local history. Persisted. A shot on
     * Visualizer, or on its way there, leaves a tombstone so a pull doesn't bring
     * its remote copy back (web parity); [alsoOnVisualizer] deletes that copy too,
     * retried on each sync until it lands. A shot never uploaded just goes.
     * The returned job completes once the local delete is on disk (null: no
     * such shot). The tombstone goes once the local delete can go ahead (its
     * deleted-shots entry is saved), before the row leaves: a delete that
     * failed locally removes nothing on Visualizer (#1082 review).
     */
    fun deleteShot(id: String, alsoOnVisualizer: Boolean = false): kotlinx.coroutines.Job? {
        val shot = library.findShot(id) ?: return null
        return library.deleteShot(id) { visualizer.tombstoneDeleted(shot, deleteRemote = alsoOnVisualizer) }
    }

    /** Every history row, newest first: the store's (#310 A3b). Over every row: read it off the main thread. */
    fun historyRows(): List<ShotRow> = library.historyRows()

    /** The history row [id] as the store holds it now, or null. Read with `ui.history.version` as a key. */
    fun historyRow(id: String): ShotRow? = library.findShot(id)

    /** [beanId]'s newest machine shot (no brew method: issue #10), the dial-in card's; over every row, so keyed by `ui.history.version`. */
    fun lastMachineShotOf(beanId: String): ShotRow? = library.historyRows().firstOrNull { it.bean?.beanId == beanId && it.brewMethod == null }

    /** Whether a shot's delete can also remove its Visualizer copy (#628): the
     *  core's `can_delete_remote` — signed in, the shots direction pushes,
     *  uploads not held, and it was uploaded or its upload is under way (shot
     *  deletes aren't Premium-gated, unlike bags). */
    fun canDeleteShotOnVisualizer(shot: ShotRow): Boolean = visualizer.canDeleteRemote(shot)

    /** Import a Beanconqueror export (JSON or chunked .zip) into the library. */
    fun importBeanconquerorUri(uri: Uri) = library.importBeanconquerorUri(uri)

    /** Open a bean in the editor (the `bean-edit` route reads this). */
    fun startEditBean(id: String) = library.startEditBean(id)

    /** Start a brand-new bean draft in the full editor. */
    fun startNewBean() = library.startNewBean()

    /** Apply edits to a bean (the editor's Save; find-or-create the roaster). */
    fun updateBean(
        id: String,
        roasterName: String,
        roasterPick: coffee.crema.core.CataloguePickRoaster? = null,
        opened: Bean? = null,
        transform: (Bean) -> Bean,
    ) = library.updateBean(id, roasterName, roasterPick, opened, transform)

    /** A FileProvider Uri for the camera to write a bag photo into. */
    fun newCameraOutputUri(beanId: String): Uri? = library.newCameraOutputUri(beanId)

    /** Store a captured / picked bag photo for [beanId]. Persisted. */
    fun setBeanImageFromUri(beanId: String, uri: Uri) = library.setBeanImageFromUri(beanId, uri)

    /** Remove a bean's bag photo. Persisted. */
    fun clearBeanImage(beanId: String) = library.clearBeanImage(beanId)

    /**
     * Remove a bean bag; reselect the first remaining if it was active.
     * [alsoOnVisualizer] mirrors the delete to its Visualizer copy (web
     * "Delete here and on Visualizer").
     */
    fun deleteBean(id: String, alsoOnVisualizer: Boolean = false) = library.deleteBean(id, alsoOnVisualizer)

    /** Whether a delete can also remove the row's Visualizer copy: signed in and the row is synced. */
    fun canDeleteOnVisualizer(visualizerId: String?): Boolean =
        visualizerId != null && _ui.value.visualizer.signedIn && _ui.value.visualizer.premium != false

    /** Duplicate a bag into a fresh row. Persisted. */
    fun duplicateBean(id: String) = library.duplicateBean(id)
    fun duplicateRoaster(id: String) = library.duplicateRoaster(id)

    /** Freeze a bag (stamps `frozenOn`, pausing freshness). Persisted. */
    fun freezeBean(id: String) = library.freezeBean(id)

    /** Defrost a bag (records `defrostedOn`, keeps `frozenOn`). Persisted. */
    fun defrostBean(id: String) = library.defrostBean(id)

    /** Archive a bag. Persisted. */
    fun archiveBean(id: String) = library.archiveBean(id)

    /** The bag-empty prompt's Archive or Keep. Archiving drops the bag as the
     *  active one too, so the next shot isn't billed to an archived bag (web's
     *  `promptBagEmpty`). */
    fun answerBagEmpty(archive: Boolean) {
        val beanId = _ui.value.bagEmptyPrompt?.beanId
        library.answerBagEmpty(archive)
        if (archive && effectiveState().activeBeanId == beanId) setActiveBean(null)
    }

    /** Close the bag-empty prompt. */
    fun dismissBagEmptyPrompt() = library.dismissBagEmptyPrompt()

    /** Unarchive a bag. Persisted. */
    fun unarchiveBean(id: String) = library.unarchiveBean(id)

    /** Toggle the brew-page favourite star. Persisted. */
    fun toggleBeanFavourite(id: String) = library.toggleBeanFavourite(id)

    /** Select the roaster the `roaster-edit` route edits (null = new draft). */
    fun startEditRoaster(id: String?) = library.startEditRoaster(id)

    /** Add a roaster to the directory. Persisted. */
    fun addRoaster(name: String, website: String?, city: String?, country: String?, notes: String, catalogueRoasterId: String? = null) =
        library.addRoaster(name, website, city, country, notes, catalogueRoasterId)

    /** Update a roaster's editable fields + catalogue link. Persisted. */
    fun updateRoaster(id: String, name: String, website: String?, city: String?, country: String?, notes: String, catalogueRoasterId: String?) =
        library.updateRoaster(id, name, website, city, country, notes, catalogueRoasterId)

    /**
     * Delete a roaster: detach its bags, or [cascade] = delete them too.
     * [alsoOnVisualizer] also deletes the Visualizer copies. Persisted.
     */
    fun deleteRoaster(id: String, alsoOnVisualizer: Boolean = false, cascade: Boolean = false) =
        library.deleteRoaster(id, alsoOnVisualizer, cascade)

    /** Whether a roaster delete can also remove Visualizer copies (signed in, not free, something synced). */
    fun canDeleteRoasterOnVisualizer(roaster: coffee.crema.core.Roaster, cascade: Boolean): Boolean =
        _ui.value.visualizer.signedIn && _ui.value.visualizer.premium != false &&
            coffee.crema.beans.roasterRemoteDeleteAvailable(roaster, _ui.value.beans, cascade)

    /** Merge [dupeId] into [canonicalId]: move its bags, tag it as a duplicate (web Roasters tab). Persisted. */
    fun mergeRoaster(canonicalId: String, dupeId: String) = library.mergeRoaster(canonicalId, dupeId)

    /** Un-merge a tagged duplicate (clear its duplicate-of pointer). Persisted. */
    fun unmergeRoaster(id: String) = library.unmergeRoaster(id)

    /** Roaster merge suggestions for the Roasters tab (core rule); empty if the core call fails. */
    fun roasterDuplicates(roasters: List<coffee.crema.core.Roaster>): List<coffee.crema.core.RoasterDuplicate> =
        runCatching { coffee.crema.beans.detectRoasterDuplicates(json, roasters) }.getOrDefault(emptyList())

    /** Open a roaster's website in the browser (best-effort). */
    fun visitRoasterWebsite(url: String?) = library.visitRoasterWebsite(url)

    /** Apply a user rating / tasting-notes edit to a logged shot. Persisted. */
    fun updateShot(id: String, rating: Int, notes: String) = library.updateShot(id, rating, notes)

    /** Set (or clear) a shot's per-upload Visualizer privacy override. */
    fun setShotPrivacy(id: String, privacy: String?) = library.setShotPrivacy(id, privacy)

    /** Set (or clear) the grind recorded on a logged shot (issue #16). */
    /** Set (null clears) a stored shot's grind: [grind] stepped or typed on [scale], as text. */
    fun setShotGrind(id: String, grind: Double?, scale: coffee.crema.core.GrindScale = coffee.crema.beans.DEFAULT_GRIND_SCALE) =
        library.setShotGrind(id, grind?.let { coffee.crema.beans.grindText(it, scale) })

    /** Re-attribute a logged shot to another bean, or none (issue #16). */
    fun setShotBean(id: String, beanId: String?) = library.setShotBean(id, beanId)


    // ── Shot detail's pending edits (X43, amended 2026-12-10) ───────────
    /** The open detail's draft: every field edit waits here until Save. */
    val shotEdits = ShotEditSession { id -> library.findShot(id) }

    /** What the history edits did, for the tests. */
    internal val shotEditCounts get() = library.shotEditCounts

    /** Change [id]'s draft; dropped for an older generation ([ShotEditSession.generation]). */
    fun editShot(id: String, gen: Int = shotEdits.generation, change: (coffee.crema.history.ShotEditDraft) -> coffee.crema.history.ShotEditDraft) =
        shotEdits.edit(id, gen, change)

    /** A new bag (or none) for [row], with the snapshot Save will take. */
    fun editShotBean(row: coffee.crema.history.ShotRow, beanId: String?, gen: Int = shotEdits.generation) {
        val s = ui.value
        val bean = beanId?.let { b -> s.beans.firstOrNull { it.id == b } }
        val roasterName = bean?.roasterId?.let { rid -> s.roasters.firstOrNull { it.id == rid }?.name }
        val snapshot = bean?.let { shotBeanSnapshot(it, roasterName) }
        shotEdits.edit(row.id, gen) { it.copy(bean = coffee.crema.history.Edit(snapshot)) }
    }

    /** The grinder [row] names; its id follows the name (setShotGrinder's rule). */
    fun editShotGrinder(row: coffee.crema.history.ShotRow, name: String?, gen: Int = shotEdits.generation) {
        val typed = name?.let { coffee.crema.core.cleanGrinderName(it) }?.takeIf { it.isNotEmpty() }
        val grinderId = ui.value.grinders.grinderNamed(typed)?.id
        shotEdits.edit(row.id, gen) { it.copy(grinder = coffee.crema.history.Edit(coffee.crema.history.GrinderEdit(typed, grinderId))) }
    }

    /** [shown]'s grind stepped to [grind] on [scale]; a speed typed in it becomes the shot's (setShotGrind's rule). */
    fun editShotGrind(shown: coffee.crema.history.ShotRow, grind: Double?, scale: coffee.crema.core.GrindScale, gen: Int = shotEdits.generation) {
        val text = grind?.let { coffee.crema.beans.grindText(it, scale) }
        shotEdits.edit(shown.id, gen) { d ->
            d.copy(grind = coffee.crema.history.GrindEdit(text, grindEditSpeed(text, shown.grindRpm), d.grind?.clearBeanGrind == true))
        }
    }

    /** [shown]'s speed set to [rpm] (null clears); the grind's trailing speed follows (setShotGrindRpm's rule). */
    fun editShotRpm(shown: coffee.crema.history.ShotRow, rpm: Int?, gen: Int = shotEdits.generation) {
        val value = rpm?.takeIf { it > 0 }
        val edit = rpmEditGrind(shown, value)
        shotEdits.edit(shown.id, gen) { d ->
            d.copy(grind = coffee.crema.history.GrindEdit(edit.grinderSetting, value, edit.clearBeanGrind || d.grind?.clearBeanGrind == true))
        }
    }

    /** [row]'s dose: a machine shot's through the core's edit (typed), a logged brew's as given. */
    fun editShotDose(row: coffee.crema.history.ShotRow, doseG: Float, gen: Int = shotEdits.generation) {
        val edit = if (row.isManualLog) {
            coffee.crema.history.EditedDose(doseG, row.doseSource)
        } else {
            runCatching { row.editedDose(doseG) }.onFailure { appendLog("Dose edit failed: ${it.message}") }.getOrNull() ?: return
        }
        shotEdits.edit(row.id, gen) { it.copy(dose = edit) }
    }

    /** [row]'s tags as the field now shows them; Save applies the net change. */
    fun editShotTags(row: coffee.crema.history.ShotRow, tags: List<String>, gen: Int = shotEdits.generation) {
        val stored = library.findShot(row.id) ?: row
        // From the tags as the field showed them (review 10).
        val shown = shotEdits.shown(stored).tags
        shotEdits.edit(row.id, gen) { d -> d.withTags(shown, tags) }
    }

    /** The tag being typed in [row]'s tags field, before Done (review 8): Save adds it, and it counts as unsaved. */
    fun editShotTagsTyped(row: coffee.crema.history.ShotRow, typed: String, gen: Int = shotEdits.generation) =
        shotEdits.edit(row.id, gen) { it.copy(tagsTyped = typed) }

    /** The date field holds a refused date ([refused]) or a good one again (review 11). */
    fun editShotDateRefused(row: coffee.crema.history.ShotRow, refused: Boolean, gen: Int = shotEdits.generation) =
        shotEdits.edit(row.id, gen) { it.copy(dateRefused = refused) }

    /** Saves run here, one at a time and in order, never on Main (review 14). */
    private val shotSaveLane = Dispatchers.Default.limitedParallelism(1)

    /**
     * Save [id]'s pending edits: one write, one bag re-settle, one sync
     * ([LibraryController.saveShotEdits]), off the main thread. The draft
     * goes when saved or when it changes nothing; a refused Save keeps it;
     * a Save over a field changed elsewhere since the draft began writes
     * nothing, says so, and keeps the draft so a second Save writes it
     * (review 6).
     */
    fun saveShotEdits(id: String): kotlinx.coroutines.Job = viewModelScope.launch { saveShotEditsNow(id) }

    /** [saveShotEdits], awaited. */
    internal suspend fun saveShotEditsNow(id: String): coffee.crema.history.ShotSaveResult {
        val draft = shotEdits.draftFor(id) ?: return coffee.crema.history.ShotSaveResult.Unchanged
        if (shotEdits.saving) return coffee.crema.history.ShotSaveResult.Refused
        shotEdits.saving = true
        val result = try {
            withContext(shotSaveLane) { library.saveShotEdits(id, draft) }
        } finally {
            shotEdits.saving = false
        }
        when (result) {
            coffee.crema.history.ShotSaveResult.Saved, coffee.crema.history.ShotSaveResult.Unchanged ->
                shotEdits.saved(draft, library.findShot(id))
            coffee.crema.history.ShotSaveResult.Refused ->
                if (draft.dateRefused) notifyUser("Fix the date before saving")
                else if (draft.tdsRefused) notifyUser("Fix the TDS before saving")
            is coffee.crema.history.ShotSaveResult.Conflict -> {
                shotEdits.rebase(result.row)
                notifyUser(coffee.crema.history.shotConflictMessage(result.fields))
            }
        }
        return result
    }

    /** Drop [id]'s pending edits. */
    fun discardShotEdits(id: String) = shotEdits.discard(id)

    // ── Brew Log (issue #10) ─────────────────────────────────────────
    /** Record a manual brew / guided-session result; debits the bag. */
    fun addManualBrew(input: LibraryController.ManualBrewInput) = library.addManualBrew(input)

    /** Open the form on [owner]'s tab — seeded from [prefill] ("Log again") or [beanId]'s bag. */
    fun openLogBrew(owner: String, prefill: coffee.crema.history.ShotMeta? = null, beanId: String? = null) = guided.openLogBrew(owner, prefill, beanId)
    fun updateLogBrew(transform: (coffee.crema.ui.brewlog.BrewLogDraft) -> coffee.crema.ui.brewlog.BrewLogDraft) =
        guided.updateLogBrew(transform)
    fun reseedLogBrew(method: String) = guided.reseedLogBrew(method)
    fun closeLogBrew() = guided.closeLogBrew()

    /** Validate + save the draft as a manual brew (bag debit included) and close the form. */
    fun saveLogBrew(nowMs: Long = System.currentTimeMillis()): Boolean = guided.saveLogBrew(nowMs)

    /** Edit a MANUAL brew row's user-entered facts (re-settles the bag on dose). */
    fun updateManualBrew(
        id: String,
        doseG: Float? = null,
        waterG: Float? = null,
        yieldG: Float? = null,
        brewTempC: Float? = null,
        durationMs: Long? = null,
        completedAtMs: Long? = null,
    ) = library.updateManualBrew(id, doseG, waterG, yieldG, brewTempC, durationMs, completedAtMs)

    /** Set a shot's forward-looking "next time" plan (local-only). */
    fun setShotNextPlan(id: String, nextPlan: String) = library.setShotNextPlan(id, nextPlan)
    /** A shot's tags (#626): saved and pushed to Visualizer as web's are. */
    fun setShotTags(id: String, tags: List<String>) = library.setShotTags(id, tags)
    fun setShotPinned(id: String, pinned: Boolean) = library.setShotPinned(id, pinned)

    /** The shots to match, by id. */
    val matchMarks: StateFlow<Set<String>> get() = library.matchMarks

    /** Whether "Use this" can mark [shot], read whole. */
    fun canMatch(shot: StoredShot): Boolean = library.canMatch(shot)

    /** "Use this" on a shot ([on]), which also puts it behind the graph, and its way back. */
    fun markToMatch(id: String, on: Boolean): kotlinx.coroutines.Job = library.markToMatch(id, on) {
        val after = coffee.crema.core.graphBehindAfterUse((_ui.value.graphBehind ?: coffee.crema.core.GraphBehind.Off).string, on)
        coffee.crema.core.GraphBehind.entries.firstOrNull { it.string == after }?.let(settings::setGraphBehind)
    }
    fun setShotPerson(id: String, field: String, name: String?) = library.setShotPerson(id, field, name)

    /** Change or clear the grinder a stored shot names; its id follows through the core (N7). */
    fun setShotGrinder(id: String, name: String?) = library.setShotGrinder(id, name)

    /** Set (null clears) a stored shot's grinding speed, rpm (the shot editor's RPM field). */
    fun setShotGrindRpm(id: String, rpm: Int?) = library.setShotGrindRpm(id, rpm)

    /**
     * Prefill Brew from a logged shot — "start from this shot". Re-activates
     * the shot's bag (while it still exists un-archived), loads its profile
     * by name, sets the QC grind to what the shot was actually pulled at,
     * and lays the shot's recorded dose / yield target over the loaded
     * recipe. Load-into-brew: no history record is created. Android
     * persists fewer targets than web (no brew-temp / pre-infuse on
     * [coffee.crema.history.StoredShot]), so the profile's own recipe
     * covers whatever the shot didn't record.
     */
    /**
     * "Start from this shot" (#610): the core's plan says what the shot sets up
     * (bag, grinder, profile, grind, and the dose, yield, brew temperature and
     * pre-infusion as next-shot overrides) and Brew carries it out. Never a
     * global setting: a different stop-on-weight or auto-tare is a notice in
     * the message. While a shot (or its start) or a guided brew runs, nothing
     * applies and the message is the lock's note.
     */
    fun startFromShot(id: String) {
        // What's on screen: on a remote, the hub's bean and profile.
        val st = effectiveState()
        // History isn't relayed: the row is this device's, from its store (#310 A3b).
        val shot = library.findShot(id) ?: return
        val stamp = java.text.SimpleDateFormat("MMM d", java.util.Locale.getDefault())
            .format(java.util.Date(shot.completedAtMs))
        // The core's gate decides instead of the lock, except on a remote.
        val gated = recipePicks.decides
        val context = if (gated) st.dialInContext(coffee.crema.core.BrewPickLockInput(shotRunning = false, guidedBrewRunning = false)) else st.dialInContext()
        val plan = dialInPlan(shot.dialInShot(stamp), context)
        val steps = object : DialInSteps {
            // Parts of the plan's one pick: the gate isn't asked again for each.
            override fun activateBean(id: String) { selectBean(id) }
            override fun activateGrinder(id: String) { selectGrinder(id, grinderName(id)) }
            override fun loadProfile(id: String) { setActiveProfile(id) }
            // A remote relays the grind as text too ("2.1.3").
            override fun setGrind(grind: String) {
                if (_ui.value.mirror == null) setGrindDial(grind) else machine.execute(MachineCommand.SetGrind(grind))
            }
            override fun adjustBrew(overrides: coffee.crema.core.CupChanges, profileId: String?) {
                if (_ui.value.mirror != null) {
                    // A remote sends the shot's own values in one dial, after
                    // the plan's pick: one the shot didn't record is left out,
                    // so the hub's new profile keeps its own (#751 review).
                    if (!overrides.isEmpty) machine.execute(MachineCommand.AdjustCup(overrides))
                    session.refreshCupNow()
                    return
                }
                // This cup from the shot, one value at a time (#662), after
                // the plan's pick: a value the shot didn't record stays the
                // profile's own.
                overrides.dose?.let { setCupValue(coffee.crema.core.CupField.Dose, it.toDouble()) }
                overrides.yield?.let { setCupValue(coffee.crema.core.CupField.Yield, it.toDouble()) }
                overrides.ratio?.let { setCupValue(coffee.crema.core.CupField.Ratio, it.toDouble()) }
                overrides.brewTemp?.let { setCupValue(coffee.crema.core.CupField.BrewTemp, it.toDouble()) }
                overrides.preinf?.let { setCupValue(coffee.crema.core.CupField.Preinf, it.toDouble()) }
            }
            override fun notify(message: String) { notifyUser(message) }
        }
        if (!gated || !plan.apply) return applyDialInPlan(plan, steps)
        // One pick for the whole plan, before any part of it: refused, nothing changes.
        val profile = plan.profileId
        val bag = plan.beanId
        val origin = coffee.crema.core.PickOrigin.MakeAgain
        val request = when {
            profile != null -> profileRequest(coffee.crema.core.PickTarget.Profile, profile, origin)
            bag != null -> bagRequest(bag, origin)
            else -> coffee.crema.core.PickRequest(target = coffee.crema.core.PickTarget.Grinder, id = plan.grinderId.orEmpty(), origin = origin)
        }
        recipePicks.pick(request, profile?.let(::profileName).orEmpty()) { applyDialInPlan(plan, steps) }
    }

    /** Apply a Quick-Controls brew override (dose/yield/brew-temp). Transient —
     *  not saved to the profile; baked into the next shot's upload by [startShot]. */
    /**
     * Set ([value]) or clear (null, ↺) one of this cup's values (#659, #662).
     * On the device holding the machine it goes to the core's cup, one value
     * at a time. A remote relays just this value (`AdjustCup` with the rest
     * left out, until the relay carries the cup, #663), or its ↺ as a clear
     * of that value (`ResetCup`), never a value worked out here; the edit
     * shows at once, laid over the hub's cup until its snapshot shows it.
     */
    fun setCupValue(field: coffee.crema.core.CupField, value: Double?) {
        if (_ui.value.mirror == null) {
            session.setCupValue(field, value)
            return
        }
        if (value == null) {
            machine.execute(MachineCommand.ResetCup(field))
        } else {
            val v = value.toFloat()
            machine.execute(
                MachineCommand.AdjustCup(
                    when (field) {
                        coffee.crema.core.CupField.Dose -> coffee.crema.core.CupChanges(dose = v)
                        coffee.crema.core.CupField.Yield -> coffee.crema.core.CupChanges(yield = v)
                        // The ratio itself (#663): the hub works out the grams.
                        coffee.crema.core.CupField.Ratio -> coffee.crema.core.CupChanges(ratio = v)
                        coffee.crema.core.CupField.BrewTemp -> coffee.crema.core.CupChanges(brewTemp = v)
                        coffee.crema.core.CupField.Preinf -> coffee.crema.core.CupChanges(preinf = v)
                    },
                ),
            )
        }
        session.refreshCupNow()
    }

    /** Reset all of this cup's changes (with Undo on the device holding the machine). */
    fun resetCup() {
        if (_ui.value.mirror == null) session.resetCup() else machine.execute(MachineCommand.ResetCup())
    }

    /** The `g | 1:x` toggle (#662): this cup's yield in [mode] (the device
     *  holding the machine; the relay carries no ratio until #663). */
    fun setCupYieldMode(mode: coffee.crema.core.YieldMode) {
        if (_ui.value.mirror == null) {
            session.setCupYieldMode(mode)
            return
        }
        // A remote relays the switched yield (#663: the relay carries the
        // ratio), worked out over the hub's cup it shows, as the hub would.
        val cup = effectiveState().resolvedCup ?: return
        val ratio = (cup.yieldTarget as? coffee.crema.core.YieldTarget.Ratio)?.value?.toDouble()
        if ((ratio != null) == (mode == coffee.crema.core.YieldMode.Ratio)) return
        val (r, g) = coffee.crema.ui.screens.switchEditorYield(ratio, cup.dose.value.toDouble(), cup.yieldG.value.toDouble())
        val changes = if (r != null) {
            coffee.crema.core.CupChanges(ratio = r.toFloat())
        } else {
            coffee.crema.core.CupChanges(yield = g.toFloat())
        }
        machine.execute(MachineCommand.AdjustCup(changes))
        session.refreshCupNow()
    }

    /** The "This cup" chip, its list and Brew's ready-card lines (#662). */
    fun cupView(): coffee.crema.core.CupView? = session.cupView()

    /** ↺ on one of this cup's values, with Undo (sets it back). */
    fun resetCupItem(item: coffee.crema.core.CupItem) {
        val c = effectiveState().resolvedCup
        val before = when (item.field) {
            coffee.crema.core.CupField.Dose -> c?.dose?.value
            coffee.crema.core.CupField.Yield -> c?.yieldG?.value
            coffee.crema.core.CupField.Ratio -> (c?.yieldTarget as? coffee.crema.core.YieldTarget.Ratio)?.value
            coffee.crema.core.CupField.BrewTemp -> c?.brewTemp?.value
            coffee.crema.core.CupField.Preinf -> c?.preinf?.value
        }?.toDouble()
        if (cupLocked()) return
        val ofRecipe = cupIsRecipes()
        setCupValue(item.field, null)
        // A recipe's comes back whole, from the core alone; a remote has none of it (#1494).
        if (before == null || ofRecipe && _ui.value.mirror != null) return
        offerCupResetUndo("${item.label} ${item.value} reset", (item.field to before).takeUnless { ofRecipe })
    }

    /** This cup's values are a recipe's one shot's (the hub's, on a remote), not a profile's. */
    fun cupIsRecipes(): Boolean = if (_ui.value.mirror == null) session.cupIsRecipes() else effectiveState().hubShotOfRun() != null

    /** Offer the Undo of a reset; [older] is a profile's value to set back once the core no longer has it. */
    private fun offerCupResetUndo(message: String, older: Pair<coffee.crema.core.CupField, Double>?) {
        cupResetUndo = older
        _ui.update { it.copy(cupResetUndo = UndoNotice(message, ++cupResetSeq)) }
    }

    /** Reset all of this cup's changes, with Undo (the core's, on the device holding the machine). */
    fun resetAllCup() {
        // The milk is still to come once the shot runs, and goes back.
        if (cupView()?.milkItems.isNullOrEmpty() && cupLocked()) return
        resetCup()
        if (_ui.value.mirror == null) offerCupResetUndo("This cup\u2019s changes reset", null)
    }

    /** A recipe's shot has started here, so this cup keeps its values (#1494): said, and true. */
    private fun cupLocked(): Boolean =
        _ui.value.mirror == null && session.cupChangeRefusal()?.also(::notifyUser) != null

    /** ↺ on the recipe's milk or steam time set for this cup (#1494), here or on the hub. */
    fun resetCupMilk(item: coffee.crema.core.CupMilkItem) {
        if (_ui.value.mirror != null) return effectiveState().cupSteam()?.takeIf { it.step.stepId == item.stepId }?.let { setSteamStep(it, null) } ?: Unit
        val runId = _ui.value.recipeRun.view?.runId ?: return
        viewModelScope.launch { recipeRun.setSteamStep(runId, item.stepId, null) }
    }

    private var cupResetUndo: Pair<coffee.crema.core.CupField, Double>? = null
    private var cupResetSeq = 0L

    /** Undo the reset [seq]: the whole cup from the core, or its words when something
     *  changed since. A profile's one value can be set back by itself. */
    fun undoCupReset(seq: Long) {
        val notice = _ui.value.cupResetUndo?.takeIf { it.seq == seq } ?: return
        _ui.update { it.copy(cupResetUndo = null) }
        val one = cupResetUndo
        cupResetUndo = null
        // A newer edit to the value since wins (#806 review).
        val setBack = { if (one != null && !effectiveState().fromCup(one.first)) setCupValue(one.first, one.second) }
        if (_ui.value.mirror != null) return setBack()
        session.undoCupEnd { refused ->
            when {
                refused == null -> Unit
                one != null && !cupIsRecipes() -> setBack()
                else -> {
                    notifyUser(refused.message)
                    // The shot is only starting: the Undo stays for a start that fails.
                    if (refused.waits) offerCupResetUndo(notice.message, one)
                }
            }
        }
    }

    /** The reset [seq]'s message went without Undo. */
    fun consumeCupResetUndo(seq: Long) = _ui.update { if (it.cupResetUndo?.seq == seq) it.copy(cupResetUndo = null) else it }

    /** Save Brew's grind to the bag (the grind line's Save). */
    fun saveBrewGrind() {
        // The relay has no grind-only Save, and a full Save would write this
        // cup to the hub's profile: a remote offers none (#806 review).
        if (_ui.value.mirror == null) library.saveBrewGrindOnly()
    }

    /** Undo the pick [seq] that cleared this cup's changes. */
    fun undoCupPick(seq: Long) = session.undoPick(seq, pick = { setActiveProfile(it) }, pickRecipe = { pickRecipe(it, origin = null) })

    /** The pick [seq]'s message went without Undo. */
    fun consumeCupPickUndo(seq: Long) = session.consumePickUndo(seq)

    /** Restore what the last cup end cleared (the device holding the
     *  machine); [onDone] hears whether anything came back. */
    fun undoCupEnd(onDone: (restored: Boolean) -> Unit = {}) {
        if (_ui.value.mirror == null) session.undoCupEnd { refused -> onDone(refused == null) } else onDone(false)
    }

    // ── Full-app backup & restore (crema-backup/v1) ──────────────────────────
    // One portable bundle: custom profiles + beans/roasters + shot history + the
    // portable settings subset, (de)serialised by the core (exportBackupBundle /
    // the line-tagged JSONL). OAuth tokens + per-device BLE/proxy state are
    // stripped on export and preserved on import — a backup moves between devices
    // without dragging this device's bindings along.

    /** Restore strategy chosen in the UI. */
    enum class RestoreMode { MERGE, WIPE }

    /** Apply a restored backup's PORTABLE settings to the live UI + persist, while
     *  preserving this device's per-device bindings (BLE addresses, LAN proxy,
     *  paired devices). Mirrors loadPrefs' hydration for the portable fields;
     *  activeProfileId is deliberately NOT restored, so a merge never hijacks the
     *  current selection. */
    private fun applyRestoredSettings(p: AppPrefs) {
        settings.restoreValues(p)
        // On a remote the core keeps following the hub's values (§7.4).
        machineConfig.pushCoreInputs(effectiveState())
        // Re-send the connect sweep's settings with the restored prefs — machine
        // registers plus the Quick-Controls steam / hot-water / flush params —
        // so a restore takes effect without waiting for the next connect or QC
        // edit (its writes are a no-op when disconnected or off-primary). Not
        // the sweep itself: only the on-ready sweep settles the link for the
        // profile sync, and a restore while the DE1 is down must not.
        session.seedMachineSettings(onReady = false)
        persistPrefs() // pushes the hub's snapshot too
    }

    /** Request that History select [id] when it next opens (the Brew "Last shot"
     *  card tap-through). */
    fun openShotInHistory(id: String?) {
        if (id != null) _ui.update { it.copy(pendingHistoryShotId = id) }
    }

    /** Clear the pending History selection once HistoryScreen has applied it. */
    fun consumePendingHistoryShot() {
        if (_ui.value.pendingHistoryShotId != null) {
            _ui.update { it.copy(pendingHistoryShotId = null) }
        }
    }

    /** Request that History filter to [beanId]'s shots when it next opens (the
     *  bean detail's "See all N shots" tap-through). */
    fun openBeanShotsInHistory(beanId: String?) {
        if (beanId != null) _ui.update { it.copy(pendingHistoryBeanId = beanId) }
    }

    /** Clear the pending History bean filter once HistoryScreen has applied it. */
    fun consumePendingHistoryBean() {
        if (_ui.value.pendingHistoryBeanId != null) {
            _ui.update { it.copy(pendingHistoryBeanId = null) }
        }
    }

    /** Load a history shot's profile onto Brew (find by name → set active). */
    fun loadProfileOnBrew(profileName: String?) {
        val name = profileName ?: return
        val match = _ui.value.profiles.firstOrNull { it.name.equals(name, ignoreCase = true) }
            ?: run { notifyUser("Profile \u201c$name\u201d isn\u2019t in your library"); return }
        // Refused mid-shot with the lock's note (#650), as Brew's picker is.
        if (loadProfile(match.id)) notifyUser("Loaded \u201c${match.name}\u201d on Brew")
    }

    /** Start steaming. Every tap sends, on every machine (#808), as
     *  de1app's `start_steam` does: a group-head machine lights Steam and
     *  waits for the press. */
    fun steam() = machine.execute(MachineCommand.StartSteam)

    /** The calibration sheet's button: Brew's Steam chip and Stop, only while
     *  [button] is still what it does. A shot may have begun since it was drawn. */
    fun tapSheetSteam(button: SheetSteam) {
        val now = effectiveState()
        if (now.sheetSteam() != button) return
        if (button != SheetSteam.Steam) stopShot() else if (now.sheetSteamReady()) steam()
    }

    /** Start steam in a recipe's Top up: Brew's Steam, only on a DE1 at rest.
     *  Hot water or a shot may have begun since it was drawn, and steam ends either. */
    fun tapRecipeTopUpSteam() {
        if (effectiveState().steamAtRest()) steam()
    }

    /** Start hot water (see [steam]). */
    fun hotWater() = machine.execute(MachineCommand.StartHotWater)

    /** Start a group-head flush / rinse (see [steam]). */
    fun flush() = machine.execute(MachineCommand.StartFlush)

    /**
     * Brew's Steam, Hot water or Flush button (X60): it does what it showed
     * when it was touched, [showedStop] for its run's Stop. The core's
     * `mode_tap` decides: a Stop always goes at once, and a start does
     * nothing for a second after a run ends. [mode] is the button's run.
     */
    fun modeTap(mode: coffee.crema.core.MachineState, showedStop: Boolean) {
        val since = _ui.value.runEndedAtMs?.let { (android.os.SystemClock.elapsedRealtime() - it).toDouble() }
        val input = coffee.crema.core.ModeTapInput(showedStop = showedStop, sinceRunEndMs = since)
        val tap = runCatching {
            json.decodeFromString(
                coffee.crema.core.ModeTap.serializer(),
                coffee.crema.core.modeTapJson(json.encodeToString(coffee.crema.core.ModeTapInput.serializer(), input)),
            )
        }.getOrElse {
            appendLog("Brew button: the core's answer failed (${it.message})")
            if (showedStop) coffee.crema.core.ModeTap.Stop else coffee.crema.core.ModeTap.Nothing
        }
        when (tap) {
            coffee.crema.core.ModeTap.Stop -> stopShot()
            coffee.crema.core.ModeTap.Start -> when (mode) {
                coffee.crema.core.MachineState.Steam -> steam()
                coffee.crema.core.MachineState.HotWater -> hotWater()
                coffee.crema.core.MachineState.HotWaterRinse -> flush()
                else -> Unit
            }
            coffee.crema.core.ModeTap.Nothing -> appendLog("Brew ${mode.string}: not started, a run ended under a second ago")
        }
    }

    /** The "Try again" on a steam / hot water / flush that never began (#653):
     *  ask for the same flow again, through the same gate. */
    fun retryFlow(seq: Long) {
        val offer = _ui.value.flowRetryOffer?.takeIf { it.seq == seq } ?: return
        consumeFlowRetryOffer(seq)
        // Never over a running flow: the request would bounce it through Idle
        // (a late entry, a group-head shot). Only from Idle or Sleep.
        val at = _ui.value.machineStateName
        if (at != coffee.crema.core.MachineState.Idle && at != coffee.crema.core.MachineState.Sleep) return
        when (offer.state) {
            coffee.crema.core.MachineState.Steam -> steam()
            coffee.crema.core.MachineState.HotWater -> hotWater()
            coffee.crema.core.MachineState.HotWaterRinse -> flush()
            else -> Unit
        }
    }

    /** The flow-retry snackbar was dismissed or timed out. */
    fun consumeFlowRetryOffer(seq: Long) = _ui.update {
        if (it.flowRetryOffer?.seq == seq) it.copy(flowRetryOffer = null) else it
    }

    /**
     * Start an espresso shot the gated way (web parity): upload the active
     * profile to the DE1, wait for the upload to complete, observe the firmware's
     * profile-download guard window, then request the Espresso state. The Espresso
     * request itself fires from the core lane's handlers on `ProfileUploadCompleted`.
     *
     * The active profile is converted from the editable `CremaProfile` shape to
     * the wire `Profile` the DE1 expects by the sans-IO core
     * ([cremaProfileToWire]); the upload's frame-write commands + the
     * `ProfileUploadStarted` event come back as a `CoreOutput` and run through the
     * shared command path.
     *
     * M2 v1 always uploads (no fingerprint-skip optimisation yet) and has no
     * pre-shot flush (no settings store on Android yet) — both are later refinements.
     */
    fun startShot() {
        // A new attempt replaces the last refusal (it sets a fresh one if
        // it's refused too).
        _ui.update { it.copy(shotStartError = null) }
        machine.execute(MachineCommand.StartShot)
    }

    /**
     * Brew's Coffee button (#1299): it does what it [showed] when it was
     * touched. The core's `coffee_tap` decides: a sleeping DE1 is only woken,
     * so no start check (a missing scale, say) gets in the way.
     */
    fun coffeeTap(showed: coffee.crema.core.CoffeeButton) {
        val asleep = _ui.value.machineStateName == coffee.crema.core.MachineState.Sleep
        val input = coffee.crema.core.CoffeeTapInput(showed = showed, asleep = asleep)
        val tap = runCatching {
            json.decodeFromString(
                coffee.crema.core.CoffeeTap.serializer(),
                coffee.crema.core.coffeeTapJson(json.encodeToString(coffee.crema.core.CoffeeTapInput.serializer(), input)),
            )
        }.getOrElse {
            appendLog("Coffee button: the core's answer failed (${it.message})")
            if (showed == coffee.crema.core.CoffeeButton.Stop) coffee.crema.core.CoffeeTap.Stop else coffee.crema.core.CoffeeTap.Nothing
        }
        when (tap) {
            coffee.crema.core.CoffeeTap.Stop -> stopShot()
            coffee.crema.core.CoffeeTap.Wake -> wake()
            coffee.crema.core.CoffeeTap.Start -> startShot()
            coffee.crema.core.CoffeeTap.Nothing -> appendLog("Coffee button: the DE1 is already awake")
        }
    }

    /** The ✕ on Brew's "Can't start shot" card. */
    fun dismissShotStartError() = _ui.update { it.copy(shotStartError = null, shotStartConnect = false) }

    /** A remote's "Tell me when ready" (#671): one notification on the
     *  firmware's Ready, then the request clears (MachineSessionController). */
    fun requestReadyNotification() = _ui.update { it.copy(readyNotifyRequested = true) }

    /** The ✕ on Brew's "Maintenance due" card: every category due now stays
     *  hidden for this session; one that comes due later still shows. */
    fun dismissMaintenance() = _ui.update {
        it.copy(maintenanceDismissed = it.maintenanceDismissed + coffee.crema.ui.components.dueMaintenance(it.maintenanceReadout))
    }

    /** Scan for and connect to a DE1 — delegate of [ConnectionController.connect].
     *  Called from the UI once the BLE runtime permissions have been granted. */
    fun connect() = connection.connect()

    /** Connect from the firmware power-cycle step: the DE1 the flash is for
     *  when its address is known, else the usual scan. */
    fun connectFirmwareDe1() {
        val address = firmware.machineAddress
        if (address != null) connection.connectTo(address) else connection.connect()
    }

    /** A user Disconnect (#320): while the machine pours it asks first, on the
     *  core's word that Crema's stops need the link; otherwise it disconnects. */
    fun requestDisconnect() {
        if (runCatching { bridge.disconnectNeedsConfirm() }.getOrDefault(false)) {
            _ui.update { it.copy(disconnectConfirm = true) }
        } else {
            disconnect()
        }
    }

    /** The answer to [requestDisconnect]'s question, [coffee.crema.core.ConfirmQuestion.DisconnectWhilePouring]. */
    fun answerDisconnect(disconnect: Boolean) {
        _ui.update { it.copy(disconnectConfirm = false) }
        val forgetting = forgetAfterDisconnect
        forgetAfterDisconnect = false
        if (!disconnect) return
        if (forgetting) forgetDe1Now() else disconnect()
    }

    /** Disconnect the DE1 — delegate of [ConnectionController.disconnect]. */
    fun disconnect() {
        // Leave the DE1's USB port charging (Decenza
        // `BatteryManager::ensureChargerOn`): smart charging may have switched
        // it off, and nothing would turn it back on once Crema is gone.
        if (_ui.value.bleState == De1BleManager.State.READY && !firmwareHolds()) {
            lane.route("USB charger on") { bridge.setUsbChargerOn(true) }
        }
        session.sweepRunner.onDropped()
        presence.linkIdleSleep(false)
        connection.disconnect()
    }

    // ---- Machine control (AND5) -------------------------------------------

    /**
     * Ask the DE1 to enter [state]. The core returns a `CoreOutput` whose
     * `Command.WriteCharacteristic(De1RequestedState)` is dispatched through the
     * shared command path — the same path the scale writes use. The Brew screen
     * (M1/M2) builds its Coffee / Stop / mode controls on this.
     */
    // ── Multi-device: where commands go (see [ProxyController]) ─────────────

    /** Where the verbs send their [MachineCommand]s: this device, or the
     *  primary while mirroring. */
    private val machine: MachineCommands get() = proxy.machine

    /** The brew-temperature dial for the profile on screen; `null` with no active profile. */
    fun brewDial(): BrewDial? = machineConfig.brewDial()

    /** Test seam: feed a hub's config frame to this device, whatever its role
     *  (AC-20: a normal device or a hub drops it). */
    @androidx.annotation.VisibleForTesting
    internal fun deliverConfigForTest(json: String) = remoteConfig.applyRemoteConfig(json)

    /** Test seam: feed a hub's grinder frame to this device, whatever its role. */
    @androidx.annotation.VisibleForTesting
    internal fun deliverGrinderForTest(json: String) = remoteConfig.applyRemoteGrinder(json)

    // ── Multi-device pairing (relay v4) ───────────────────────────────────────
    // The pairing ceremony, the pins and the keys live in [ProxyController]
    // (relay-v4.json, its own credential file); nothing here is persisted.

    /** The hub's code dialog: the hub user typed [code] and chose a scope. */
    fun submitPairingCode(code: String, canControl: Boolean) = proxy.submitPairingCode(code, canControl)

    /** The hub's code dialog was cancelled. */
    fun cancelPairing() = proxy.cancelPairing()

    /** Remote: pair with the hub at [host]:[port]. */
    fun pairWith(host: String, port: Int, label: String) = localNetwork.withAccess { proxy.pairWith(host, port, label) }

    /** Remote: Pair again with the saved target (after the upgrade, or once
     *  the hub couldn't be verified; spec §6.3, §6.4). */
    fun pairAgain() = localNetwork.withAccess { proxy.pairAgain() }

    /** Remote: cancel the pairing in progress (the code sheet's Cancel). */
    fun cancelRemotePairing() = proxy.cancelRemotePairing()

    /** Remote: close the code sheet after its outcome. */
    fun dismissPairing() = proxy.dismissPairing()

    /** Remote: the code sheet's Try again (three new attempts). */
    fun retryRemotePairing() = localNetwork.withAccess { proxy.retryRemotePairing() }

    /** Reset this device's pairing key (every pairing is cleared). */
    fun resetPairingKey() = proxy.resetPairingKey()

    /** The one-time key-reset notice was shown. */
    fun dismissKeyResetNotice() = proxy.dismissKeyResetNotice()

    /** The upgrade banner / "Pair again" status was dismissed. */
    fun dismissUpgradeNotice() = proxy.dismissUpgradeNotice()

    /** Settings ▸ Advanced ▸ Paired devices ▸ Pair a device: accept new devices for a while. */
    fun openPairingWindow() = localNetwork.withAccess { proxy.openPairingWindow() }

    /** Stop accepting new devices now. */
    fun closePairingWindow() = proxy.closePairingWindow()

    /** Remote: connect through the pinned hub [hubId] (a superseded pin's explicit pick). */
    fun connectToPinnedHub(hubId: String) = localNetwork.withAccess { proxy.connectToPinnedHub(hubId) }

    /** Remote: forget the hub [hubId] (it has to pair again). */
    fun forgetHub(hubId: String) = proxy.forgetHub(hubId)

    /** Revoke a paired device (Settings ▸ Advanced ▸ Paired devices): its pin is
     *  dropped and a live session ends now; it has to pair again to reconnect. */
    fun forgetPairedDevice(id: String) = proxy.forgetRemote(id)

    /** The Paired devices rows' actions, for both shells. */
    internal fun relayPairingActions() = RelayPairingActions(
        openWindow = ::openPairingWindow,
        closeWindow = ::closePairingWindow,
        forgetRemote = ::forgetPairedDevice,
        forgetHub = ::forgetHub,
        connectHub = ::connectToPinnedHub,
        resetKey = ::resetPairingKey,
        dismissUpgradeBanner = ::dismissUpgradeNotice,
    )

    /** Wake a sleeping DE1: every Wake control, the screensaver and the scale
     *  button's pill. It never stops anything (#1301). */
    fun wake() = machine.execute(MachineCommand.Wake)

    /** Put the DE1 to sleep. Marked here too, for a mirror's own screensaver. */
    fun sleep() {
        presence.markAppSleepRequest()
        machine.execute(MachineCommand.Sleep)
    }

    /** The debug panel's raw Espresso request, skipping the start sequence.
     *  Not available while mirroring. */
    fun startEspresso() = machine.execute(MachineCommand.RawEspresso)

    /** Stop a running shot (return to idle). */
    fun stopShot() {
        dropWaiting()
        machine.execute(MachineCommand.Stop)
    }

    /** Stop or Purge in a recipe's foot: Brew's Stop, only while [button] is
     *  still what it does. The flow may have changed since it was drawn. */
    internal fun tapRecipeStop(button: coffee.crema.ui.brewlog.RunFoot) {
        if (effectiveState().brewStop() == button) stopShot()
    }

    /** Smart-charging mode for the DE1's USB port. Persisted; the next minute's check applies it. */
    fun setUsbChargingMode(mode: String) {
        _ui.update { it.copy(machineSettings = it.machineSettings.copy(usbChargingMode = mode)) }
        persistPrefs()
        session.usbChargerTick()
    }

    // ── Settings: machine setters (Settings → Machine / Advanced / Service) ────
    // Thin VM wrappers so the Settings screen calls the VM (matching the
    // theme / scale-config pattern) rather than the bridge directly. Reads /
    // setters are safe while disconnected — the bridge returns a command JSON
    // and with no BLE link nothing is written.

    /** Set the mains heater voltage (120 or 230; anything else is a no-op). */
    fun setHeaterVoltage(volts: Int) = machineConfig.setHeaterVoltage(volts)

    /** Override the AC mains frequency (0 = auto-detect, 50 or 60; anything else is a no-op). */
    fun setLineFrequency(hz: Float) = machineConfig.setLineFrequency(hz)

    /** On-demand GitHub release check (Settings → About, issue #36). */
    fun checkForUpdates() {
        if (_ui.value.updateCheckBusy) return
        _ui.update { it.copy(updateCheckBusy = true) }
        viewModelScope.launch {
            val info = coffee.crema.update.checkForUpdates(json)
            _ui.update { it.copy(updateInfo = info, updateCheckBusy = false) }
        }
    }

    /** Daily automatic release check toggle. Turning it on runs a check right
     *  away if one is due. */
    fun setAutoUpdateCheck(on: Boolean) {
        _ui.update { it.copy(deviceSettings = it.deviceSettings.copy(autoUpdateCheck = on)) }
        persistPrefs()
        if (on) maybeAutoUpdateCheck()
    }

    /** One opt-in daily release check (issue #36 follow-up): at most one
     *  attempt per 24 h, stamped up front so a failed check retries tomorrow
     *  rather than on every launch; notifies (snackbar) exactly once per new
     *  version. Never runs unless [MainUiState.autoUpdateCheck] is on. */
    private fun maybeAutoUpdateCheck() {
        val s = _ui.value
        if (!s.autoUpdateCheck) return
        val now = System.currentTimeMillis()
        val last = s.lastUpdateCheckAtMs
        if (last != null && now - last < AUTO_UPDATE_CHECK_INTERVAL_MS) return
        _ui.update { it.copy(deviceSettings = it.deviceSettings.copy(lastUpdateCheckAtMs = now)) }
        persistPrefs()
        viewModelScope.launch {
            val info = coffee.crema.update.checkForUpdates(json)
            if (info.error != null) return@launch // quiet — retries tomorrow
            _ui.update { it.copy(updateInfo = info) }
            // Notify about the channel this build rides: nightlies track the
            // rolling nightly tag, everything else tracks stable.
            val current = coffee.crema.BuildConfig.VERSION_NAME
            val candidate = if (current.contains("nightly")) info.latestNightly else info.latestStable
            // Strictly newer, never merely different: being ON the newest build
            // (or ahead of it with a local build) must stay quiet. `!=` here
            // notified users on the latest nightly about the very build they
            // were running, on every check.
            if (coffee.crema.update.isNewerBuild(current, candidate) &&
                candidate != _ui.value.lastSeenLatestVersion
            ) {
                notifyUser("Update available — Crema $candidate (you’re on $current)")
                _ui.update { it.copy(deviceSettings = it.deviceSettings.copy(lastSeenLatestVersion = candidate)) }
                persistPrefs()
            }
        }
    }

    /** Re-read the auto-detector's resolved line frequency. */
    fun refreshLineFrequency() = machineConfig.refreshLineFrequency()

    /** Set the maximum shot duration, seconds (null = clear the cap). */
    fun setMaxShotDuration(seconds: Float?) = machineConfig.setMaxShotDuration(seconds)

    // ── Live mode switches (M2 — no restart) — see [ProxyController] ────────

    /** Become a standalone NORMAL device. On a remote this is Stop, which
     *  leaves the remote role like Connect directly. */
    fun switchToNormal() = remoteConfig.switchToNormal()

    /** Connect through the hub at [host]:[port]: the picker's "Connect through". */
    fun switchToSecondary(host: String, port: Int) = localNetwork.withAccess { remoteConfig.switchToSecondary(host, port) }

    /** A remote whose hub is unreachable, or no longer holds the DE1, connects
     *  the machine itself. */
    fun connectDirectly() = remoteConfig.connectDirectly()

    /** The Hub mode switch (Settings ▸ Multi-device); [anyway] is the user's
     *  "Turn on anyway" past a discovered hub's warning. */
    fun setHubMode(on: Boolean, anyway: Boolean = false) {
        // Turning it off needs no network access.
        if (on) localNetwork.withAccess { remoteConfig.setHubMode(true, anyway) } else remoteConfig.setHubMode(false, anyway)
    }

    /** True while MainActivity should show the local network dialog ([LocalNetworkGate]). */
    val localNetworkRequests: kotlinx.coroutines.flow.StateFlow<Boolean> get() = localNetwork.requests

    /** MainActivity showed the local network dialog. */
    fun onLocalNetworkRequestShown() = localNetwork.onRequestShown()

    /** The local network dialog's answer ([canAskAgain]: Android will show it again). */
    fun onLocalNetworkResult(granted: Boolean, canAskAgain: Boolean) = localNetwork.onResult(granted, canAskAgain)

    /** The picker's Allow: ask for local network access with nothing waiting on it. */
    fun requestLocalNetwork() = localNetwork.ask()

    /** Re-read the local network grant (the activity resumed; Settings may have changed it). */
    fun refreshLocalNetwork() = localNetwork.refresh()

    /** The T6 confirmation's answer: "Use <hub>'s" ([useHub]) or "Keep mine". */
    fun resolveAdoption(useHub: Boolean) = remoteConfig.resolveAdoption(useHub)

    /** A full AppPrefs from the current UI state ([SettingsController.currentPrefs]). */
    private fun currentPrefs() = settings.currentPrefs()

    /** [SettingsController.persistPrefsNow]: the T6 commit's awaited save. */
    private suspend fun persistPrefsNow() = settings.persistPrefsNow()

    /** Persist the current prefs snapshot ([SettingsController.persistPrefs]);
     *  a no-op until the initial load. */
    private fun persistPrefs() {
        if (devicesHydrated) coffee.crema.MachineNotices.revokeIfMachineChanged(getApplication(), noticeMachine())
        settings.persistPrefs()
    }

    /** Queue a user-facing message (snackbar) + keep it in the log. Public so the
     *  Activity can surface e.g. a denied BLE permission — a connect tap must never
     *  fail silently. */
    fun notifyUser(message: String) {
        appendLog(message)
        _ui.update { it.copy(userMessages = it.userMessages + message, status = message) }
    }

    /** MainActivity consumed the head snackbar message. */
    fun consumeUserMessage() {
        _ui.update { it.copy(userMessages = it.userMessages.drop(1)) }
    }

    /**
     * Set the flow-calibration multiplier. Routes the resulting MMR write
     * through the shared command path and re-reads the register so the row
     * reflects the machine's confirmed value.
     */
    /** Settings › Calibration opened: read temperature and pressure calibration (#631). */
    fun readCalibrations() = machineConfig.readCalibrations()

    /** Apply a temperature or pressure calibration (#631): null when it went
     *  out, else the core's sentence for why not. */
    fun writeCalibration(target: coffee.crema.core.CalTarget, reported: Float, measured: Float): String? =
        machineConfig.writeCalibration(target, reported, measured)

    fun setFlowMultiplier(multiplier: Float) {
        editOwnSetting(Setting.FLOW_MULTIPLIER) {
            // The machine default (#674): on a managed machine it reaches the
            // DE1 when the active profile uses it; the core writes only when
            // the machine is idle, and reads it back itself.
            flowCal.setMachineDefault(multiplier)
        }
    }

    /** Start a descale cycle (Settings → Water → "Run now"). */
    fun startDescale() = machine.execute(MachineCommand.StartDescale)

    /** Start a cleaning cycle (Settings → Water → "Run now"). */
    fun startClean() = machine.execute(MachineCommand.StartClean)

    /**
     * Cancel the maintenance cycle core is following (Settings → Water's
     * Cancel): drops a Descale / Clean held for preheat on old firmware, or
     * asks a running one to stop. Progress arrives as `MaintenanceProgress`.
     */
    fun cancelMaintenance() = machine.execute(MachineCommand.CancelMaintenance)

    /** Enable/disable auto-tare at shot start (Quick Controls). Optimistic. Persisted. */
    fun setAutoTare(enabled: Boolean) = machine.execute(MachineCommand.SetAutoTare(enabled))

    /**
     * Enable/disable stop-on-weight (Quick Controls). The yield target comes from
     * the active profile; this just arms/disarms the behaviour. Optimistic.
     */
    fun setStopOnWeight(enabled: Boolean) = machine.execute(MachineCommand.SetStopOnWeight(enabled))

    /** Quick Controls' yield dot: this profile's weight target on or off, the setting unchanged. */
    fun setYieldTarget(on: Boolean) = session.setYieldTarget(on)

    /**
     * Opt into the profile's max-volume stop racing stop-at-weight while a
     * scale is connected (Settings → Shot behaviour). Off (default) = volume
     * only applies as the no-scale fallback. Purely core-side (SAV) — the
     * firmware tail volume stop is never uploaded, so no re-upload needed;
     * a mid-shot flip re-targets the armed AutoStop via the core's refresh.
     */
    fun setVolumeStopWithScale(on: Boolean) {
        editOwnSetting(Setting.VOLUME_STOP_WITH_SCALE) {
            _ui.update { it.copy(machineSettings = it.machineSettings.copy(volumeStopWithScale = on)) }
            runCatching { bridge.setVolumeStopWithScale(on) }.onFailure {
                appendLog("Set volume-stop-with-scale failed: ${it.message}")
            }
            persistPrefs()
        }
    }

    /**
     * Opt into stopping on the core's flow-estimated cup weight while no scale
     * is connected (Settings → Shot behaviour). Off (default). Core-side only;
     * a mid-shot flip re-targets the armed AutoStop via the core's refresh.
     */
    fun setFlowEstimateStop(on: Boolean) {
        editOwnSetting(Setting.FLOW_ESTIMATE_STOP) {
            _ui.update { it.copy(machineSettings = it.machineSettings.copy(flowEstimateStop = on)) }
            runCatching { bridge.setFlowEstimateStop(on) }.onFailure {
                appendLog("Set flow-estimate stop failed: ${it.message}")
            }
            persistPrefs()
        }
    }

    /** "Hot water after the shot" (#864), opt-in. Off, any water to come is off at once. */
    fun setWaterAfterShot(on: Boolean) = editOwnSetting(Setting.WATER_AFTER_SHOT) {
        _ui.update { it.copy(machineSettings = it.machineSettings.copy(waterAfterShot = on)) }
        pushWaterFollow()
        persistPrefs()
    }

    /** Hand the core the switch, and show what comes of it. */
    private fun pushWaterFollow() {
        runCatching { bridge.setWaterFollow(_ui.value.waterAfterShot) }
            .onFailure { appendLog("Set hot water after the shot failed: ${it.message}") }
        readWaterFollow()
        recipeRun.refresh()
    }

    /** The core's `WaterFollowChanged`: its row in Settings, and a new look at the cards. */
    private fun readWaterFollow() {
        val setting = runCatching { json.decodeFromString(coffee.crema.core.WaterFollowSetting.serializer(), bridge.waterFollowSettingJson()) }
            .onFailure { appendLog("Hot water after the shot unreadable: ${it.message}") }.getOrNull()
        _ui.update { it.copy(waterFollow = it.waterFollow.copy(setting = setting, rev = it.waterFollow.rev + 1)) }
    }

    /** The nightly trial's delay between the shot and its water; null is the usual one. */
    fun setWaterTrialDelay(seconds: Int?) {
        if (waterTrial == null) return
        bridge.setWaterTrialDelay(seconds?.toUInt())
        _ui.update { it.copy(waterFollow = it.waterFollow.copy(trialDelayS = seconds)) }
    }

    /** "Steam from milk weight" (#848): the core follows it ([steamMilk]). */
    fun setSteamFromMilk(on: Boolean) = editOwnSetting(Setting.STEAM_FROM_MILK) {
        _ui.update { it.copy(machineSettings = it.machineSettings.copy(steamFromMilk = on)) }
        machineConfig.pushSteamFromMilk(_ui.value)
        persistPrefs()
    }

    /** "Learn from my stops" (#848), opt-in. */
    fun setSteamLearnFromStops(on: Boolean) = editOwnSetting(Setting.STEAM_LEARN_FROM_STOPS) {
        _ui.update { it.copy(machineSettings = it.machineSettings.copy(steamLearnFromStops = on)) }
        machineConfig.pushSteamFromMilk(_ui.value)
        persistPrefs()
    }

    // ── Auto-connect (per device) ─────────────────────────────────────────────

    /** "Forget" the remembered DE1: asks first (#618), on both shells. */
    fun forgetDe1() = _ui.update { it.copy(forgetConfirm = coffee.crema.core.ForgetKind.De1) }

    /**
     * Which scale the shared Forget question is asking about, and the address
     * that role remembered when it was asked: a Yes forgets only that
     * assignment, never a replacement paired meanwhile.
     */
    private data class ScaleForget(val role: ScaleRole, val address: String?)
    private var scaleForget: ScaleForget? = null

    private fun rememberedScaleAddress(role: ScaleRole): String? = when (role) {
        ScaleRole.Cup -> connection.state.value.rememberedScaleAddress
        ScaleRole.Dose -> doseConnection.state.value.rememberedAddress
    }

    private fun scalePairingInProgress() = scalePairing.state.value != null || scalePairing.pending

    /** "Forget" either remembered scale: asks first (#618). */
    fun forgetScale() = requestScaleForget(ScaleRole.Cup)

    fun forgetDoseScale() = requestScaleForget(ScaleRole.Dose)

    private fun requestScaleForget(role: ScaleRole) {
        if (!scaleAssignmentAllowed() || scalePairingInProgress()) return
        scaleForget = ScaleForget(role, rememberedScaleAddress(role))
        _ui.update { it.copy(forgetConfirm = coffee.crema.core.ForgetKind.Scale) }
    }

    /**
     * The answer to Forget's question (#618). Yes: no more reconnects (after
     * a dropout or on launch), the "nearby" association goes, and the device
     * disconnects, a deliberate disconnect, not a dropout. A DE1 that is
     * pouring asks [coffee.crema.core.ConfirmQuestion.DisconnectWhilePouring] first, and is forgotten only
     * when that is confirmed too.
     */
    fun answerForget(forget: Boolean) {
        val kind = _ui.value.forgetConfirm ?: return
        _ui.update { it.copy(forgetConfirm = null) }
        if (!forget) return
        when (kind) {
            coffee.crema.core.ForgetKind.Scale -> {
                val asked = scaleForget ?: return
                scaleForget = null
                // Dropped if a pairing started, or the role's assignment changed,
                // while the question was open.
                if (!scaleAssignmentAllowed() || scalePairingInProgress()) return
                if (rememberedScaleAddress(asked.role) != asked.address) return
                when (asked.role) {
                    ScaleRole.Cup -> {
                        setScaleAutoConnect(false)
                        disconnectScale()
                    }
                    ScaleRole.Dose -> {
                        scalePairing.cancelRole(ScaleRole.Dose)
                        doseConnection.disconnect(forget = true)
                    }
                }
            }
            coffee.crema.core.ForgetKind.De1 -> {
                if (runCatching { bridge.disconnectNeedsConfirm() }.getOrDefault(false)) {
                    forgetAfterDisconnect = true
                    _ui.update { it.copy(disconnectConfirm = true) }
                } else {
                    forgetDe1Now()
                }
            }
        }
    }

    /** A Forget waiting on the pouring question ([answerDisconnect]). */
    private var forgetAfterDisconnect = false

    private fun forgetDe1Now() {
        setDe1AutoConnect(false)
        disconnect()
    }

    /** Per-device "Auto-connect" toggle for the DE1 — delegate of
     *  [ConnectionController.setDe1AutoConnect]. */
    private fun setDe1AutoConnect(on: Boolean) {
        // Forgetting the DE1 also drops its companion association.
        if (!on) connection.state.value.rememberedDe1Address?.let { if (companion.isAssociated(it)) companion.remove(it) }
        connection.setDe1AutoConnect(on)
        if (!on) {
            // Nothing asked of the forgotten DE1 reaches the next one.
            bridge.setRememberedDe1("")
            window.onDe1Gone()
            refreshCompanion()
        }
    }

    /** Per-device "Auto-connect" toggle for the scale (the scale-side twin). */
    private fun setScaleAutoConnect(on: Boolean) {
        if (!on) connection.state.value.rememberedScaleAddress?.let { if (companion.isAssociated(it)) companion.remove(it) }
        connection.setScaleAutoConnect(on)
        if (!on) refreshCompanion()
    }

    /**
     * Enable/disable steam eco mode (Quick Controls). Returns a `CoreOutput` (an
     * MMR write) routed through the shared command path. Optimistic.
     */
    fun setSteamEco(enabled: Boolean) {
        editOwnSetting(Setting.STEAM_ECO) {
            _ui.update { it.copy(machineSettings = it.machineSettings.copy(steamEco = enabled)) }
            persistPrefs()
            val at = SystemClock.elapsedRealtime().toULong()
            lane.route("Set steam eco") { bridge.enableSteamEcoMode(enabled, at) }
        }
    }

    // ── Quick-Controls steam / hot-water / flush (issue 14) ──────────────────
    // Persisted QC overrides that stick + take priority. On change we update
    // UiState, persist, and write to the machine. Steam temp/time + hot-water
    // temp/vol share one packet (cuuid_0B), which the core writes
    // read-modify-write: the group target is the effective profile's, and the
    // fields QC doesn't model (flags, timeouts, espresso volume) survive;
    // steam flow + flush temp/time are separate writes.

    /** The hot-water dose — the Quick Controls' Time · ml · Ratio card sets the
     *  mode and the mode's value in one edit. A machine setting: a remote
     *  refuses it ("Change on <hub>"). */
    fun setHotWaterDose(dose: coffee.crema.core.HotWaterDose) = machine.execute(MachineCommand.SetHotWaterDose(dose))

    /** Steam timeout, seconds (Quick Controls). Persisted; RMW write. */
    fun setQcSteamTime(seconds: Float) = machine.execute(MachineCommand.SetQc(QcField.STEAM_TIME, seconds))

    /** Steam flow rate, ml/s (Quick Controls). Persisted; standalone write. */
    fun setQcSteamFlow(mlPerS: Float) = machine.execute(MachineCommand.SetQc(QcField.STEAM_FLOW, mlPerS))

    /** Steam temperature, °C (Quick Controls). Persisted; RMW write. */
    fun setQcSteamTemp(tempC: Float) = machine.execute(MachineCommand.SetQc(QcField.STEAM_TEMP, tempC))

    /** Hot-water temperature, °C (Quick Controls). Persisted; RMW write. */
    fun setQcHotWaterTemp(tempC: Float) = machine.execute(MachineCommand.SetQc(QcField.HOT_WATER_TEMP, tempC))

    /** Hot-water volume, ml: also switches the dose to volume mode (the card
     *  edits the whole dose with [setHotWaterDose]). Persisted; RMW write. */
    fun setQcHotWaterVolume(ml: Float) = machine.execute(MachineCommand.SetQc(QcField.HOT_WATER_VOLUME, ml))

    /** Flush timeout, seconds (Quick Controls). Persisted; standalone write. */
    fun setQcFlushTime(seconds: Float) = machine.execute(MachineCommand.SetQc(QcField.FLUSH_TIME, seconds))

    /** Flush temperature, °C (Quick Controls). Persisted; standalone write. */
    fun setQcFlushTemp(tempC: Float) = machine.execute(MachineCommand.SetQc(QcField.FLUSH_TEMP, tempC))

    /**
     * Grinder click (Quick Controls). Persisted so it sticks + recorded onto the
     * next shot (issue 15). Grind never reaches the machine — it's a log/record
     * value — so there's no machine write, just persistence.
     */
    fun setQcGrind(clicks: Float) =
        // As text on the active grinder's scale (on a remote, the hub's), the
        // core's grind_text: no one-decimal rounding (#488 round 2).
        machine.execute(MachineCommand.SetGrind(coffee.crema.beans.grindText(clicks.toDouble(), effectiveState().activeGrindScale())))

    /**
     * A typed grind that isn't a plain number ("2.1.3", "6 + a tooth", #28):
     * Brew's grind as typed, trimmed (the core's text-grind rule, N2), on a
     * remote relayed as text. Blank changes nothing.
     */
    fun setQcGrindText(text: String) {
        val grind = text.trim().takeIf { it.isNotEmpty() } ?: return
        machine.execute(MachineCommand.SetGrind(grind))
    }

    /** Brew's grind, set by a bag or grinder pick on the device that owns
     *  the session (#488, review F9): persisted and pushed to remotes. Text
     *  as picked ("2.1.3" included); null = not set (Brew shows it blank). */
    private fun setGrindDial(value: String?) {
        _ui.update { it.copy(qcGrind = value) }
        persistPrefs()
        proxy.pushConfig()
    }

    /** Show/hide a live-chart channel (Quick Controls). Persisted display pref. */
    fun toggleChartChannel(key: String, enabled: Boolean) = settings.toggleChartChannel(key, enabled)

    // ── Display units (issue 44) ──────────────────────────────────────────────
    // Display prefs: nothing is sent to the machine and no canonical value
    // changes — flipping a unit only re-renders existing readouts through
    // `Format.kt`. Persisted so the choice survives a restart. The weight unit
    // also goes to the core, which picks the scale's LCD unit from it.

    /** Weight readout unit (`"g" | "oz"`). Persisted display pref; the core and a connected scale follow it. */
    fun setWeightUnit(unit: String) = machineConfig.setWeightUnit(unit).also { session.refreshCupNow() } // The picked recipe's yield is in it.

    /** Temperature readout unit (`"C" | "F"`). Persisted display pref. */
    fun setTempUnit(unit: String) = settings.setTempUnit(unit)

    /** Pressure readout unit (`"bar" | "psi"`). Persisted display pref. */
    fun setPressureUnit(unit: String) = settings.setPressureUnit(unit)

    /** Volume readout unit (`"ml" | "floz"`). Persisted display pref. */
    fun setVolumeUnit(unit: String) = settings.setVolumeUnit(unit)

    /** Water-tank readout style (`"ml" | "percent"`). Persisted display pref. */
    fun setWaterLevelUnit(unit: String) = settings.setWaterLevelUnit(unit)

    /** Low-water warning threshold, canonical ml (0 = off). Persisted. */
    fun setWaterWarnMl(ml: Float) = machineConfig.setWaterWarnMl(ml)

    /** The machine's own refill threshold, raw sensor mm. Persisted and written through. */
    fun setWaterRefillPointMm(mm: Float) = machineConfig.setWaterRefillPointMm(mm)

    /** Daily automatic Google Drive backup toggle (issue #36). Turning it on
     *  runs a backup right away if one is due. */
    fun setAutoDriveBackup(on: Boolean) {
        _ui.update { it.copy(deviceSettings = it.deviceSettings.copy(autoDriveBackup = on)) }
        persistPrefs()
        if (on) drive.autoBackupIfDue(true, _ui.value.driveBackupWeekly, _ui.value.driveBackupWifiOnly)
    }

    /** Automatic Drive backup weekly rather than daily (#311). Persisted, device-local. */
    fun setDriveBackupWeekly(weekly: Boolean) {
        _ui.update { it.copy(deviceSettings = it.deviceSettings.copy(driveBackupWeekly = weekly)) }
        persistPrefs()
    }

    /** Automatic backups only on Wi-Fi (#311). Persisted, device-local. */
    fun setDriveBackupWifiOnly(on: Boolean) {
        _ui.update { it.copy(deviceSettings = it.deviceSettings.copy(driveBackupWifiOnly = on)) }
        persistPrefs()
        if (!on) drive.autoBackupIfDue(_ui.value.autoDriveBackup, _ui.value.driveBackupWeekly, false)
    }

    /** Automatic Drive copies this device keeps (#311); the next backup prunes to it. */
    fun setDriveCopiesKeep(keep: Int) = drive.setAutoBackupKeep(keep)

    /** How many automatic copies [keep] would delete at the next backup, or null when Drive can't be listed. */
    suspend fun driveCopiesOverLimit(keep: Int): Int? = drive.copiesOverLimit(keep)

    /**
     * BLE sessions whose raw capture is kept (#311). Persisted, device-local;
     * the sessions past it go now, pinned shots' sessions spared.
     */
    fun setBleSessionsKeep(keep: Int) {
        _ui.update { it.copy(deviceSettings = it.deviceSettings.copy(bleSessionsKeep = keep)) }
        persistPrefs()
        bleRecorder.pruneTo(keep)
    }

    /** How many session captures [keep] would delete now, for the preview. */
    fun bleSessionsOverLimit(keep: Int): Int = bleRecorder.sessionsOverLimit(keep).size

    /** Fan-on temperature threshold, °C (0..=60). Persisted and written through. */
    fun setFanThreshold(tempC: Float) = machineConfig.setFanThreshold(tempC)

    /** Opt-in "require scale to start" block (geota/crema#29). Persisted. */
    fun setRequireScale(on: Boolean) = machineConfig.setRequireScale(on)

    /** DE1 firmware two-tap steam stop. Persisted and written through. */
    fun setSteamTwoTap(enabled: Boolean) = machineConfig.setSteamTwoTap(enabled)

    /** The pre-shot flush preference: persisted, and latched in the core. */
    fun setPreFlush(enabled: Boolean) = machineConfig.setPreFlush(enabled)

    /** The post-steam purge preference: persisted, and latched in the core. */
    fun setSteamPurge(enabled: Boolean) = machineConfig.setSteamPurge(enabled)

    /** Keep the screen awake while a shot pulls (Settings → Display). Persisted. */
    fun setKeepScreenOnBrew(enabled: Boolean) = settings.setKeepScreenOnBrew(enabled)

    /** Settings › Notifications (X37): re-read the switches and Android's
     *  side (the permission, a blocked channel). Settings calls it on resume. */
    fun refreshNotifications() {
        val state = coffee.crema.NotificationSwitches.state(getApplication())
        _ui.update { it.copy(notifications = state) }
    }

    fun setNotificationsOn(on: Boolean) {
        coffee.crema.NotificationSwitches.setMaster(getApplication(), on)
        refreshNotifications()
    }

    fun setBackgroundWakeUpdates(on: Boolean) {
        coffee.crema.NotificationSwitches.setBackgroundWake(getApplication(), on)
        refreshNotifications()
    }

    fun setShotDoneNotices(on: Boolean) {
        coffee.crema.NotificationSwitches.setShotDone(getApplication(), on)
        refreshNotifications()
    }

    fun setDescaleDueNotices(on: Boolean) {
        coffee.crema.NotificationSwitches.setDescaleDue(getApplication(), on)
        refreshNotifications()
    }

    /** The association the notice may name. Never infer a target from a remote,
     * replay, partial cold hydration, or a role in transition. */
    internal fun noticeMachine(): coffee.crema.NoticeMachine? {
        val state = _ui.value
        if (!devicesHydrated || state.mirror != null || proxy.state.value.role != state.multiDevice.proxyRole) return null
        return coffee.crema.NoticeMachine.of(connection.state.value.rememberedDe1Address, state.multiDevice.proxyRole, state.multiDevice.replayPrimary)
    }

    private fun noticeMachineReady(machine: coffee.crema.NoticeMachine): Boolean {
        val link = connection.state.value
        return link.de1 == De1BleManager.State.READY && link.de1Address.equals(machine.address, ignoreCase = true) &&
            ble.connectedAddress.equals(machine.address, ignoreCase = true)
    }

    private fun notificationSleepAuthorized(receipt: coffee.crema.ShotSleepReceipt): Boolean =
        noticeMachineReady(receipt.machine) && coffee.crema.MachineNotices.acceptedSleep(getApplication(), receipt, noticeMachine())

    /** A shot kept here: Shot done, when Crema isn't on screen (#825). */
    private fun onShotKept(shot: coffee.crema.history.StoredShot) {
        // Every newer kept local shot supersedes the old notice, even when
        // this one will not be posted because Crema is on screen.
        coffee.crema.MachineNotices.clearShotDone(getApplication())
        if (presence.appInForeground) return
        val text = coffee.crema.shotDoneText(shot.yieldG, shot.durationMs, shot.profileName, _ui.value.weightUnit)
        val machine = noticeMachine()?.takeIf(::noticeMachineReady)
        coffee.crema.MachineNotices.shotDone(getApplication(), shot.id, text, machine)
    }

    /**
     * Descale due, once per descale cycle (#825), on the device that drives
     * the DE1: a remote shows the hub's maintenance but never posts it. A
     * cycle found due with the notice off counts as handled, so turning it on
     * later doesn't post a stale reminder.
     */
    private fun checkDescaleDue(state: coffee.crema.core.MaintenanceState, readout: coffee.crema.core.MaintenanceReadout?) {
        if (readout == null || _ui.value.mirror != null || _ui.value.multiDevice.proxyRole == "secondary") return
        val app = getApplication<Application>()
        val notified = coffee.crema.NotificationSwitches.descaleNotifiedFor(app)
        if (!coffee.crema.descaleNoticeDue(readout.descaleEnabled, readout.descaleOk, state.descaleAtMs, notified)) return
        coffee.crema.NotificationSwitches.setDescaleNotifiedFor(app, state.descaleAtMs)
        coffee.crema.MachineNotices.descaleDue(app, readout.descaleSinceLitres)
    }

    /** Ask Crema's navigation for [dest] (a notification's tap). */
    fun requestNav(dest: String) = _ui.update { it.copy(navRequest = dest) }

    /** Guided-brew cue sound (Settings → Display, the Brew setup bell). Persisted as an explicit choice. */
    fun setBrewCueSound(enabled: Boolean) = settings.setBrewCueSound(enabled)

    /** Guided-brew cue vibration (Settings → Display). Persisted as an explicit choice. */
    fun setBrewCueHaptics(enabled: Boolean) = settings.setBrewCueHaptics(enabled)

    /** Devices → Grinder "Save each shot's grind to its bag" (#488). */
    fun setGrindAutoSave(enabled: Boolean) = settings.setGrindAutoSave(enabled)

    /** Devices → Grinder "Show in Devices and the rail" (off by default). */
    fun setGrinderInDevices(enabled: Boolean) = settings.setGrinderInDevices(enabled)

    /** Devices → Grinder "Apply bag and recipe settings to the grinder" (on by default, GW3). */
    fun setGrinderApplySettings(enabled: Boolean) = settings.setGrinderApplySettings(enabled)

    /** Brew's grind note's Undo: put back what the last apply changed (GW3). */
    fun undoGrinderApply() = grinderController.undoApply()

    /** The recipe's grinder message [seq] left Brew (#861). */
    fun consumeRecipeGrinderNote(seq: Long) = grinderController.consumeRecipeNote(seq)

    /** What grinder record [grinderId]'s grinder is set to now: the live
     *  settings while the connected grinder is linked to it, else null (GW3). */
    fun grinderSettingsFor(grinderId: String?): coffee.crema.core.GrinderSyncSettings? =
        grinderController.liveSettingsFor(grinderId)

    /** The grinder record the connected grinder is linked to while it is live, else null (GW3). */
    fun connectedGrinderRecordId(): String? = grinderController.linkedRecordWhileLive()

    /** The connected grinder's presets while it is linked to [grinderId] (GW3). */
    fun grinderPresetsFor(grinderId: String?): List<coffee.crema.core.GrinderPreset>? =
        grinderController.presetsFor(grinderId)

    /**
     * Devices → Scale → Scale buttons: what [button] (long press: [long]) of
     * a [model] scale does in [context]; null removes the entry (the default,
     * or "Same as above" for a recipe's override). Saved and pushed to the
     * core.
     */
    fun setScaleButtonAction(
        model: String,
        button: Int,
        long: Boolean,
        context: coffee.crema.core.ButtonContext,
        action: coffee.crema.core.ButtonAction?,
        role: coffee.crema.core.ScaleRole = coffee.crema.core.ScaleRole.Cup,
    ) {
        settings.setScaleButtonAction(model, button, long, context, action, role)
        machineConfig.pushScaleButtons(_ui.value)
    }

    /** Scale buttons "Reset to defaults": every entry for [model] cleared. */
    fun resetScaleButtons(model: String, role: coffee.crema.core.ScaleRole = coffee.crema.core.ScaleRole.Cup) {
        settings.resetScaleButtons(model, role)
        machineConfig.pushScaleButtons(_ui.value)
    }

    /** "Show what a press did": the scale-button pill on or off. */
    fun setShowButtonFeedback(on: Boolean) = settings.setShowButtonFeedback(on)

    /** "Send webhooks" (#661). Shared; a remote shows the hub's choice, read-only. */
    fun setWebhookEnabled(on: Boolean) = editOwnSetting(Setting.WEBHOOK_ENABLED) {
        settings.updateWebhooks { it.copy(enabled = on) }
    }

    /** The webhook URL, as typed: the core's rule is checked at every send. */
    fun setWebhookUrl(url: String) = editOwnSetting(Setting.WEBHOOK_URL) {
        settings.updateWebhooks { it.copy(url = url) }
    }

    /** One event's switch ([event] is the wire name, `shotCompleted` …). */
    fun setWebhookEvent(event: String, on: Boolean) = editOwnSetting(Setting.WEBHOOK_EVENTS) {
        settings.updateWebhooks { it.copy(events = it.events.with(event, on)) }
    }

    /** Why the webhook URL field's value won't be sent to, or null (allowed, or blank). */
    fun webhookUrlProblem(url: String): String? = coffee.crema.net.webhookUrlVerdict(url, json).reason

    /** "Send test": a test event to the URL now, and the result line. */
    suspend fun sendTestWebhook(): String = webhooks.sendTest(effectiveState().webhooks.url)
    fun setSmoothPressure(on: Boolean) = settings.setSmoothPressure(on)
    fun setGraphBehind(value: coffee.crema.core.GraphBehind) = settings.setGraphBehind(value)

    /** The scale-button pill [seq] timed out or was dismissed. */
    fun dismissScaleButtonPill(seq: Long) = scaleController.dismissScaleButtonPill(seq)

    /** The pill's button: "Set up" opens Devices › Scale, "Wake" wakes the DE1. */
    fun onScaleButtonPillAction(pill: ScaleButtonPill) {
        dismissScaleButtonPill(pill.seq)
        when (pill.action) {
            ScaleButtonPillAction.SetUp -> {
                openDevicesTab("scale")
                _ui.update { it.copy(navRequest = "scale") }
            }
            ScaleButtonPillAction.Wake -> wake()
            null -> Unit
        }
    }

    /** The nav host went to [MainUiState.navRequest]. */
    fun consumeNavRequest() = _ui.update { it.copy(navRequest = null) }

    /** Settings → Brew defaults: the dose / ratio / temp / pre-infusion a NEW
     *  profile seeds from ([startNewProfile] → brewDefaultsJson). Persisted. */
    fun setBrewDefaults(doseG: Float, ratio: Float, brewTempC: Float, preinfuseS: Float) =
        settings.setBrewDefaults(doseG, ratio, brewTempC, preinfuseS).also { session.refreshCup() }

    // ── Bean library — see [LibraryController] ──────────────────────────────

    /** Set (or with `null`, clear) the active bean (the Brew bean block). Persisted. */
    fun setActiveBean(id: String?) {
        // Another bag is a pick, which the gate decides (§3.4); none is not.
        val st = effectiveState()
        if (id == null || id == st.activeBeanId || !recipePicks.decides) return selectBean(id)
        recipePicks.pick(bagRequest(id, coffee.crema.core.PickOrigin.Picker), st.beans.firstOrNull { it.id == id }?.name.orEmpty()) { selectBean(id) }
    }

    private fun bagRequest(id: String, origin: coffee.crema.core.PickOrigin): coffee.crema.core.PickRequest {
        val st = effectiveState()
        fun linked(bag: String?) = st.beans.firstOrNull { it.id == bag }?.linkedProfileId
        return coffee.crema.core.PickRequest(
            target = coffee.crema.core.PickTarget.Bag, id = id, origin = origin,
            bagChangesProfile = linked(id) != linked(st.activeBeanId),
        )
    }

    private fun selectBean(id: String?) {
        // On a remote the hub answers a pick with what it changed (F6): shown
        // here, with this device's own Undo, which needs the name of the hub's
        // grinder before the pick.
        val grinderBefore = effectiveState().activeGrinder()?.name
        machine.execute(MachineCommand.SetActiveBean(id)) { outcome ->
            if (outcome is CommandOutcome.BagPicked) library.showRelayedBagSelection(outcome.selection, grinderBefore)
        }
    }

    /** Pick Brew's grinder (#488), or none: on a remote, relayed to the hub
     *  like a bag pick, with the picked record's name, so the hub checks it
     *  is the same grinder (follow-up 19). The pickers list this device's own. */
    fun setActiveGrinder(id: String?) {
        val name = id?.let(::grinderName)
        val make = { selectGrinder(id, name) }
        val request = coffee.crema.core.PickRequest(
            target = coffee.crema.core.PickTarget.Grinder, id = id.orEmpty(), origin = coffee.crema.core.PickOrigin.Picker,
        )
        if (recipePicks.decides) recipePicks.pick(request, name.orEmpty(), make) else make()
    }

    private fun grinderName(id: String): String? = _ui.value.grinders.firstOrNull { it.id == id }?.name

    private fun selectGrinder(id: String?, name: String?) = machine.execute(MachineCommand.SetActiveGrinder(id, name))

    // ── Maintenance — see [MaintenanceController] ───────────────────────────

    /** Mark the water filter cleaned (rebaseline to the current total). */
    fun markFilterCleaned() = maintenance.markFilterCleaned()
    fun markScreenCleaned() = maintenance.markScreenCleaned()
    fun markBurrsReplaced(grinderId: String) = maintenance.markBurrsReplaced(grinderId)

    /** Mark a descale done (rebaseline to the current total). */
    fun markDescaled() = maintenance.markDescaled()

    /** Mark a clean cycle done (reset its hour counter). */
    fun markCleaned() = maintenance.markCleaned()

    // ── App settings ──────────────────────────────────────────────────────────

    /** Load persisted app preferences at startup. */
    /**
     * The resume hook (session-holder deep dive §7.2): restore the core state
     * a session carries across launches, after the library and the prefs and
     * before connect, through the core's `session_resume` (recipes-unified
     * §3.14) with the session blob. The blob is this cup (#662), saved on each
     * change until it ends; the desired profile follows it once the profiles
     * load. A run resumes from its history checkpoint when
     * the route opens ([RecipeRunController.boot]), never from this blob. The
     * resume is queued on the core lane, ahead of anything the connect brings.
     */
    private suspend fun resumeCoreState() {
        runCatching { cupStore.load() }
            .onSuccess { blob -> if (blob != null) session.resumeSession(blob) else session.loadCup(null) }
            .onFailure { appendLog("This cup's seed failed: ${it.message}") }
    }

    private suspend fun loadPrefs() {
        val p = settings.read()
        settings.hydratePrefs(p)
        // Prime the background keep-alive with the resolved setting (#65).
        bgConnection.setEnabled(p.keepConnectedScreenOff ?: settings.isTablet)
        settings.markLoaded()
        // The cap, behaviour toggles, stop targets and idle-sleep timer go
        // to the core now (it doesn't echo them back). On a remote that is
        // the hub's values: a snapshot that landed before the load finished
        // isn't clobbered by this device's own (§7.4).
        machineConfig.pushCoreInputs(effectiveState())
        // Core state comes back before anything connects (deep dive §7.2), so
        // the connect sweep sees it.
        resumeCoreState()
        // Hydrate the remembered addresses, arm each manager's reconnect loop,
        // and cold-start auto-connect to each remembered device.
        bridge.setRememberedDe1(p.de1Address.orEmpty())
        connection.hydrateRemembered(p.de1Address, p.scaleAddress, p.scaleName)
        // A headless window waits for this to know whether a DE1 is paired.
        devicesHydrated = true
        // A launch re-arms the scheduled wake (after a force stop, B1-4).
        viewModelScope.launch(Dispatchers.IO) { coffee.crema.headless.WakeAlarms.rearm(getApplication()) }
        coffee.crema.MachineNotices.revokeIfMachineChanged(getApplication(), noticeMachine())
        window.check()
        widgetWriter.start()
        // The dose scale (#665): its settings to the core, then its link.
        _ui.update { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(fillBrew = p.doseScaleFillBrew, tareCup = p.doseScaleTareCup, avoidAuto = p.doseScaleAvoidAuto))) }
        lane.route("Dose fill") { bridge.setDoseFillEnabled(p.doseScaleFillBrew) }
        bridge.setDoseCupTareEnabled(p.doseScaleTareCup)
        lane.route("Avoid Auto") { bridge.setDoseAvoidAutoEnabled(p.doseScaleAvoidAuto) }
        doseConnection.hydrate(p.doseScaleAddress, p.doseScaleName)
        settings.devicesRestored()
        grinderController.hydrate()
        thermometerController.hydrate()
        // Companion associations: the system's list is the truth (a removal in
        // system settings wins over the stored id); restart presence observation.
        refreshCompanion()
    }

    // ── Companion-device presence — see [PresenceController] ─────────────────

    /** Re-read the associations, restart presence observation, mirror into the UI. */
    fun refreshCompanion() = presence.refreshCompanion()

    /** The remembered address to associate for [device], or null. */
    fun companionTargetAddress(device: coffee.crema.ble.companion.CompanionDevice): String? =
        presence.companionTargetAddress(device)

    /** The system dialog created the association. */
    fun onCompanionAssociated(device: coffee.crema.ble.companion.CompanionDevice, address: String, id: Int?) {
        if (device == coffee.crema.ble.companion.CompanionDevice.DE1) coffee.crema.MachineNotices.clearShotDone(getApplication())
        presence.onCompanionAssociated(device, address, id)
    }

    /** The association didn't happen (cancelled, not found, unsupported). */
    fun onCompanionSetupEnded(reason: String?) = presence.onCompanionSetupEnded(reason)

    /** Settings → "Remove": stop watching for the device and drop the association. */
    fun removeCompanion(device: coffee.crema.ble.companion.CompanionDevice) {
        if (device == coffee.crema.ble.companion.CompanionDevice.DE1) coffee.crema.MachineNotices.clearShotDone(getApplication())
        presence.removeCompanion(device)
    }

    /** Default barista name (free text), stamped on each new shot and brew log. Persisted. */
    fun setBaristaName(name: String) = settings.setBaristaName(name)

    /** "Sleep after" — idle minutes before Crema puts the DE1 to sleep (0 =
     *  Never), snapped to one of the core's choices. Persisted; the timer
     *  restarts from now. */
    fun setIdleSleepMin(minutes: Int) {
        editOwnSetting(Setting.IDLE_SLEEP) {
            val choices = idleSleepChoices()
            val snapped = choices[idleSleepIndex(minutes, choices)]
            _ui.update { it.copy(machineSettings = it.machineSettings.copy(idleSleepMin = snapped)) }
            persistPrefs()
            presence.configureIdleSleep(snapped)
        }
    }

    /**
     * Turn off schedule (B1-swipe), from the scheduled window's notification,
     * which may come before this session loaded its prefs (B1-4 review 8):
     * the committed prefs get the switch off at once (which moves the
     * schedule revision on and cancels the alarm, so the core refuses the
     * alarm's ticket), then, once the prefs are loaded, the session's own
     * schedule too, if its load read them before that write.
     */
    private fun turnOffSchedule() {
        viewModelScope.launch {
            val loaded = settings.loaded
            val off = settings.turnOffScheduleCommitted()
            android.util.Log.i("WakeAlarms", "Turn off schedule: committed ${if (off) "off" else "not written"}, session prefs ${if (loaded) "loaded" else "not loaded yet"}")
            settings.ready.await()
            _ui.value.machineSchedule?.takeIf { it.enabled }?.let { setMachineSchedule(it.copy(enabled = false)) }
        }
    }

    /** Whether this session's prefs load landed, for tests. */
    @androidx.annotation.VisibleForTesting
    internal val settingsLoadedForTest: Boolean get() = settings.loaded

    /** The session's user is at Crema's screen (the backstop leaves the
     *  machine to them). */
    val attended: Boolean get() = presence.appInForeground

    /** When this session's core will sleep the machine by itself, UTC ms
     *  (its "Sleep after" or an unattended wake's cap), or null when it
     *  won't or is due now: the sleep backstop's check (B1-4 review 4). */
    fun unattendedSleepAtWallMs(): Long? {
        val now = SystemClock.elapsedRealtime()
        val due = runCatching { bridge.idleSleepDueMs()?.toLong() }.getOrNull() ?: return null
        return (due - now).takeIf { it > 0 }?.let { System.currentTimeMillis() + it }
    }

    /**
     * The scheduled wake / sleep (Settings → Machine sleep). Persisted and
     * handed to the core, which runs it while Crema is open, or kept connected
     * in the background while plugged in; with exact alarms, a classic DE1's
     * wake also starts a headless window with Crema closed (the save re-arms
     * it, B1-4). A Bengle also keeps the wake times in its firmware, so it
     * wakes with Crema closed.
     * A wake never changes the selected profile.
     */
    fun setMachineSchedule(schedule: coffee.crema.core.MachineSchedule) {
        editOwnSetting(Setting.MACHINE_SCHEDULE) {
            _ui.update { it.copy(machineSettings = it.machineSettings.copy(machineSchedule = schedule)) }
            persistPrefs()
            presence.pushSchedule()
        }
    }

    /** Sleep the machine when Crema is quit (swiped from recents) — the
     *  [QuitSleep] handler consumes this at fire time. */
    fun setSleepOnQuit(on: Boolean) = settings.setSleepOnQuit(on)

    /** Keep the DE1 connected + auto-reconnecting while the screen is off (#65).
     *  Persisted as an explicit value (overriding the form-factor default); the
     *  keep-alive service still only engages while the device is charging. */
    fun setKeepConnectedScreenOff(on: Boolean) {
        _ui.update { it.copy(deviceSettings = it.deviceSettings.copy(keepConnectedScreenOff = on)) }
        persistPrefs()
        bgConnection.setEnabled(on)
        if (on) presence.setUpNearby(explicit = true)
    }

    /** A screen / route change — activity for the idle-sleep timer. */
    fun noteNavigation() = presence.noteNavigation()

    // ── Sleep & screensaver ───────────────────────────────────────────────────

    /** A touch: activity for the saver's idle clock and the idle-sleep timer
     *  (MainActivity's root interceptor, Initial pass, never consumes). */
    fun noteUserInteraction() = presence.noteUserInteraction()

    fun noteDisplayActivity() = presence.noteDisplayActivity()

    val displayLastActivity get() = presence.displayLastActivity

    /** Foreground/background transitions from [MainActivity]'s
     *  onStart/onStop. Returning counts as user presence: the saver's idle
     *  clock is bumped (so it doesn't fire seconds after a long absence) and
     *  the idle-sleep timer restarts (its throttled presence poke goes with
     *  it). Backgrounding by itself is not activity — the timer keeps
     *  counting in the background for as long as the process lives. */
    fun setAppForeground(foreground: Boolean) {
        presence.appInForeground = foreground
        // The scan runs fast in front, balanced behind (LinkScheduler).
        proxy.transport.setAppForeground(foreground)
        // Someone opened Crema: an unattended wake is attended now, and the
        // core's own "Sleep after" holds; no backstop (B1-4 review 4).
        if (foreground) viewModelScope.launch(Dispatchers.IO) { coffee.crema.headless.WakeAlarms.cancelBackstop(getApplication()) }
        // A history store that wouldn't open is tried again on each return (#310 P3a).
        if (foreground && historyLoad.isCompleted && _ui.value.historyRetries() && !_ui.value.machineTaken()) retryHistory()
        inFront.value = foreground
        // The space may have gone, or come back, while Crema was away (#310 P6a).
        if (foreground && historyLoad.isCompleted) library.checkStorage()
        // The Visualizer retry queue's tick and network trigger run only in
        // the foreground (F17).
        visualizer.onForegroundChanged(foreground)
        // A foreground service may only be STARTED from the foreground (Android
        // 12+); the keep-alive is therefore armed while visible and survives the
        // screen turning off after (#65).
        if (!foreground) pushKeepAliveLock()
        bgConnection.setForeground(foreground)
        if (foreground) {
            // A headless session's first foreground: the UI-only startup it held back.
            awaitingForeground?.let { work ->
                awaitingForeground = null
                work.forEach { it() }
            }
            // Someone opened Crema: a headless window detaches (#821).
            window.onAppForeground()
            presence.noteForegroundReturn()
            // Coming back is when a slow reconnect hurts: interrupt any
            // remembered device's backoff / 60 s lurk wait and try NOW (the
            // foreground scan isn't throttled). Debounced per device, a no-op
            // for READY / mid-handshake / user-disconnected devices.
            connection.kickReconnect(coffee.crema.ble.ReconnectTrigger.FOREGROUND)
            // An association removed in system settings shows up here.
            if (settings.loaded) refreshCompanion()
        }
    }

    // ── The headless window (#821) ─────────────────────────────────────────

    /**
     * Start a headless window for [reason] ([coffee.crema.SessionOwner.startWindow]).
     * [builtSession]: this start built the session, so the window may end
     * it. With Crema in front there is no window, only the gated one-way
     * call. Main thread, inside the caller's background-start exemption.
     */
    fun startWindow(reason: coffee.crema.headless.WindowReason, builtSession: Boolean) {
        window.start(reason, builtSession, appInFront = presence.appInForeground)
        if (window.live && windowTicker?.isActive != true) {
            // Absolute deadlines, checked on every input and on this short
            // tick; the backstop alarm covers Doze.
            windowTicker = viewModelScope.launch {
                while (window.live) {
                    kotlinx.coroutines.delay(WINDOW_CHECK_MS)
                    window.check()
                }
            }
        }
    }

    /** An unattended headless window runs: a swipe from recents is ignored (X38). */
    val windowUnattended: Boolean get() = window.unattended

    /** A window notification action or its backstop ([coffee.crema.headless.WindowActionReceiver]). */
    fun onWindowAction(action: String, windowId: Int) {
        when (action) {
            coffee.crema.headless.WindowActionReceiver.ACTION_SLEEP_NOW -> window.sleepNow(windowId)
            coffee.crema.headless.WindowActionReceiver.ACTION_KEEP_AWAKE -> window.keepAwake(windowId)
            coffee.crema.headless.WindowActionReceiver.ACTION_BACKSTOP -> window.onBackstop(windowId)
            // B1-swipe: the schedule's switch, off; the DE1 is left as it is.
            coffee.crema.headless.WindowActionReceiver.ACTION_TURN_OFF_SCHEDULE ->
                if (window.scheduledWindow && windowId == window.windowId) turnOffSchedule()
        }
    }

    /** The window's state, for tests. */
    @androidx.annotation.VisibleForTesting
    internal val windowForTest: coffee.crema.headless.HeadlessWindow get() = window

    /** What stops a window before it connects: no Bluetooth, no permission,
     *  a remote, no DE1 to connect to. Wait while the prefs load. */
    private fun windowPreflight(): coffee.crema.headless.Preflight {
        val app = getApplication<Application>()
        val granted = androidx.core.content.ContextCompat.checkSelfPermission(
            app,
            android.Manifest.permission.BLUETOOTH_CONNECT,
        ) == android.content.pm.PackageManager.PERMISSION_GRANTED
        if (!granted) return coffee.crema.headless.Preflight.Fail("Nearby devices is off for Crema.")
        val adapter = app.getSystemService(android.bluetooth.BluetoothManager::class.java)?.adapter
        if (adapter?.isEnabled != true) return coffee.crema.headless.Preflight.Fail("Bluetooth is off.")
        if (!devicesHydrated) return coffee.crema.headless.Preflight.Wait
        window.notificationReceipt?.let {
            if (!coffee.crema.MachineNotices.acceptedSleep(app, it, noticeMachine())) {
                return coffee.crema.headless.Preflight.Fail("The Shot done notice is no longer current for this machine.")
            }
        }
        if (_ui.value.multiDevice.proxyRole == "secondary") {
            return coffee.crema.headless.Preflight.Fail("This device is a remote: its hub drives the DE1.")
        }
        if (connection.state.value.rememberedDe1Address == null) {
            return coffee.crema.headless.Preflight.Fail("No DE1 is paired with Crema.")
        }
        return coffee.crema.headless.Preflight.Ok
    }

    /** The window's end, when it built this session: `endSession(HeadlessDone)`,
     *  posted so the window's own call returns first. */
    private fun endWindowSession() {
        val owner = getApplication<Application>() as? coffee.crema.SessionOwner ?: return
        android.os.Handler(android.os.Looper.getMainLooper()).post {
            if (owner.liveSession() !== this) return@post
            // A window started on this session after that one ended (an
            // action queued ahead of this post) keeps it, and owns it now
            // (#1029 1027-11).
            if (window.live) {
                window.adoptSession()
                return@post
            }
            // Someone opened Crema in the same gap: the session is the
            // screen's now, so only the window's own leg goes.
            if (attended) {
                bgConnection.stopHeadlessLeg()
                return@post
            }
            owner.endSession(coffee.crema.SessionEnd.HeadlessDone)
        }
        afterWindowEndPostedForTest?.invoke()
    }

    /** Test seam: runs right after a window's end posts the session's end. */
    @androidx.annotation.VisibleForTesting
    internal var afterWindowEndPostedForTest: (() -> Unit)? = null

    /** Run [block] on Main (from the lane). */
    private fun onMain(block: () -> Unit) {
        viewModelScope.launch(kotlinx.coroutines.Dispatchers.Main) { block() }
    }

    /** "Retry now" on a reconnecting device row ([de1] = the DE1, else the scale). */
    fun retryReconnectNow(de1: Boolean) = connection.retryNow(de1)

    /** "Retry now" on the dose scale: abandons a stuck attempt for a fresh one,
     *  or connects the remembered dose scale now. */
    fun retryDoseScaleNow() = doseConnection.kick(coffee.crema.ble.ReconnectTrigger.USER_RETRY)

    /** Tap-to-wake: dismiss the saver (and, if set, wake a sleeping DE1). */
    fun dismissSaver() = presence.dismissSaver()

    /** Test seam: the machine's sleep is one the idle timer sent (a saver tap may wake it). */
    @androidx.annotation.VisibleForTesting
    internal val sleepIsIdleTimersForTest: Boolean get() = presence.sleepIsIdleTimers

    /** Set the screensaver idle timeout, minutes (0 = never). Persisted. */
    fun setScreensaverAfterMin(minutes: Int) = settings.setScreensaverAfterMin(minutes)

    fun setKeepScreenAwake(choice: coffee.crema.core.KeepScreenAwake) = settings.setKeepScreenAwake(choice)

    /** Toggle the coupled machine wake on saver dismiss. Persisted. */
    fun setWakeMachineWithSaver(on: Boolean) = settings.setWakeMachineWithSaver(on)

    /** Undo an aborted-shot discard: persist the held shot after all. */
    fun undoDiscardShot() = library.undoDiscardShot()

    /** The discard snackbar timed out / was dismissed — drop the held shot. */
    fun consumeDiscardToast() = library.consumeDiscardToast()

    // ── Maintenance intervals (web WaterSection "Maintenance intervals") ─────

    /** Set the water-filter capacity (litres). Persisted + readout recomputed. */
    fun setFilterCapacity(litres: Double) = maintenance.setFilterCapacity(litres)
    fun setScreenInterval(shots: Int, days: Int) = maintenance.setScreenInterval(shots, days)
    fun setScreenReminderEnabled(on: Boolean) = maintenance.setScreenReminderEnabled(on)
    fun setBurrInterval(grinderId: String, kg: Double) = maintenance.setBurrInterval(grinderId, kg)
    fun setBurrReminderEnabled(grinderId: String, on: Boolean) = maintenance.setBurrReminderEnabled(grinderId, on)

    /** Set the descale interval (litres). Persisted + readout recomputed. */
    fun setDescaleInterval(litres: Double) = maintenance.setDescaleInterval(litres)

    /** Set the clean-cycle interval (hours). Persisted + readout recomputed. */
    fun setCleanInterval(hours: Double) = maintenance.setCleanInterval(hours)

    fun setFilterReminderEnabled(on: Boolean) = maintenance.setFilterReminderEnabled(on)

    fun setDescaleReminderEnabled(on: Boolean) = maintenance.setDescaleReminderEnabled(on)

    fun setCleanReminderEnabled(on: Boolean) = maintenance.setCleanReminderEnabled(on)

    /** Start a steam-rinse cycle (Settings → Water → "Run now"). */
    fun startSteamRinse() = machine.execute(MachineCommand.StartSteamRinse)

    /** Set the Bengle cup-warmer plate temperature (0–80 °C) and re-read the
     *  register so the UI reflects what the machine accepted. */
    fun setCupWarmerTemp(tempC: Int) {
        editOwnSetting(Setting.CUP_WARMER_TEMP) {
            lane.route("Set cup warmer temp", asked = Asked("the cup warmer\u2019s temperature", onlyHere = true)) { bridge.setCupWarmerTemperature(tempC.coerceIn(0, 80).toUByte()) }
            lane.route("Read cup warmer temp") { bridge.readMmr(MmrReg.CUP_WARMER_TEMP) }
        }
    }

    /** Show/hide the inline debug panel (Settings → Advanced). Persisted. */
    fun setShowDebugPanel(on: Boolean) = settings.setShowDebugPanel(on)

    // ── Multi-device proxy: the manual hub address (emulators, no NSD) ──────
    fun setProxyPrimaryHost(host: String) = settings.setProxyPrimaryHost(host)

    fun setProxyPrimaryPort(port: Int) = settings.setProxyPrimaryPort(port)

    /** Debug: replay a captured shot as a fake DE1 when primary (emulator demos).
     *  Restart-to-apply (read at primary-start). Off = a real primary uses live BT. */
    fun setReplayPrimary(enabled: Boolean) {
        if (enabled != _ui.value.multiDevice.replayPrimary) coffee.crema.MachineNotices.clearShotDone(getApplication())
        settings.setReplayPrimary(enabled)
    }

    /** Set the theme mode (`"system"` / `"light"` / `"dark"`) and persist. */
    fun setThemeMode(mode: String) = settings.setThemeMode(mode)

    /**
     * Restore defaults — the core's rule (`reset_settings`, the one web uses):
     * every shared setting back to its default except the weight unit and the
     * mains line frequency, which are facts about the user's setup. The role,
     * the hub target, paired devices, the DE1 / scale bindings and the other
     * Android-only extras stay. Applied like a restore ([applyRestoredSettings]:
     * pushed to the core, the machine settings re-sent, persisted).
     */
    fun resetPreferences() {
        val (reset, lineHz) = currentPrefs().resetCommon(_ui.value.lineFreqOverride)
        applyRestoredSettings(reset)
        // The core keeps the line frequency; nothing to send unless it differs.
        if (lineHz != _ui.value.lineFreqOverride) setLineFrequency(lineHz)
    }

    /**
     * Import de1app settings (#656): read the picked `settings.tdb` and show
     * the core's plan. Nothing is saved until [confirmDe1appImport]. Only the
     * device holding the DE1 imports: the row is gated on a remote.
     */
    fun reviewDe1appImport(uri: Uri) {
        if (_ui.value.mirror != null) return
        viewModelScope.launch {
            val text = runCatching {
                withContext(Dispatchers.IO) {
                    getApplication<Application>().contentResolver.openInputStream(uri)?.use { it.reader().readText() }
                }
            }.getOrNull()
            when (val review = if (text == null) null else currentPrefs().reviewDe1appImport(text)) {
                null -> notifyUser(coffee.crema.settings.NOT_A_SETTINGS_TDB)
                is coffee.crema.settings.De1appImportReview.Note -> notifyUser(review.message)
                is coffee.crema.settings.De1appImportReview.Changes -> _ui.update { it.copy(de1appImport = review) }
            }
        }
    }

    /** Save the confirmed import like a restore: pushed to the core, the
     *  machine settings re-sent, persisted. */
    fun confirmDe1appImport() {
        val review = _ui.value.de1appImport ?: return
        _ui.update { it.copy(de1appImport = null) }
        if (_ui.value.mirror != null) return
        applyRestoredSettings(currentPrefs().withDe1appImport(review.plan))
        notifyUser(coffee.crema.settings.de1appImportedMessage(review.plan))
    }

    /** The import dialog was dismissed: nothing is saved. */
    fun dismissDe1appImport() = _ui.update { it.copy(de1appImport = null) }

    /**
     * Erase ALL user data — bean library, roasters and bag photos, shot
     * history, custom profiles, recipes, preferences, maintenance counters,
     * the learned stop-at-weight model, BLE session captures, and the
     * Visualizer / Decent / Google Drive stores (sign-ins, sharing settings,
     * sync cursors and activity logs), and the paired devices, as the web's
     * factory reset does (#1152). Built-in profiles remain (they aren't
     * user data); the active profile reseeds to the first built-in via
     * [refreshProfiles]. Irreversible.
     *
     * Refused, with nothing erased, while [eraseRefusal] has a reason. Waits
     * for the startup load, which would otherwise put what it read before the
     * erase back in memory, pairings included.
     *
     * Memory first, so nothing can save the old values again; then, in one
     * coroutine, every store file is DELETED with all its copies (`.bak`,
     * `.tmp`, `.corrupt-*`) — saving an empty value would keep the old file
     * as `.bak` (final review 05 N-1) — and a last sweep removes any copy an
     * in-flight save left behind. The Visualizer and Drive grants are revoked
     * after their tokens are gone from disk.
     */
    fun eraseAll(): Job {
        eraseRefusal()?.let { why ->
            notifyUser(why)
            return kotlinx.coroutines.CompletableDeferred(Unit)
        }
        if (!startupLoad.isCompleted) return eraseOnceLoaded()
        saver.beginErase()
        // Before the settings go back to their defaults: none of those are
        // written to a DE1 this device is leaving.
        forgetAllDevices()
        coffee.crema.MachineNotices.clearShotDone(getApplication())
        // Reset the maintenance counters too (a fresh-install state).
        val from = EraseFrom(maintenance.erase(), restoreLeftovers())
        // A fresh stop-at-weight model (null = start learning again).
        lane.post { runCatching { bridge.loadSawModelJson(null) } }
        // And an empty flow-calibration ledger (#673): the next shot's save
        // would otherwise write the old rows straight back.
        lane.post { runCatching { bridge.loadFlowCalibrationJson(null) } }
        // And no learned warm-ups (#671).
        lane.post { runCatching { bridge.loadWarmupModelJson(null) } }
        // Nor learned thermometer leads (#853).
        lane.post { runCatching { bridge.loadMilkLeadJson(null) } }
        // Nor the steam calibration and its stops (#848).
        steamMilk.eraseInMemory()
        milkStop.eraseInMemory()
        // This cup goes with the rest (#662): the core starts an empty one.
        lane.route("New cup") { bridge.loadCupJson(null, android.os.SystemClock.elapsedRealtime().toULong()) }
        // Every preference back to its default in memory too (barista name,
        // grinder, units, …): the next persistPrefs would otherwise write the
        // old values straight back.
        applyRestoredSettings(AppPrefs(idleSleepMin = defaultIdleSleepMin().toInt()))
        // The library/history/custom-profile share (UI rows + the
        // active-profile reseed via refreshProfiles).
        library.eraseAll()
        // Memory is wiped: the disk half must finish even if the ViewModel
        // ends meanwhile, or the next launch reads the old data back (#760).
        // Started whatever the scope's state, and not cancelled by it (#754).
        return viewModelScope.launch(start = kotlinx.coroutines.CoroutineStart.ATOMIC) {
            kotlinx.coroutines.withContext(kotlinx.coroutines.NonCancellable) { eraseStored(from) }
        }
    }

    /** [eraseAll] once the startup load, and the capture recovery it starts,
     *  are done. It runs though the user leaves meanwhile: the load ends with
     *  the ViewModel, so only what is stored is left to erase. */
    private fun eraseOnceLoaded(): Job = viewModelScope.launch(start = kotlinx.coroutines.CoroutineStart.ATOMIC) {
        kotlinx.coroutines.withContext(kotlinx.coroutines.NonCancellable) {
            startupLoad.join()
            recipeBootRecovery?.join()
            if (viewModelScope.coroutineContext[Job]?.isActive == true) {
                eraseAll().join()
            } else {
                companion.removeAll()
                eraseStored(EraseFrom(maintenance.erase(), restoreLeftovers()))
            }
        }
    }

    /**
     * Why Erase can't run now, or null (#1152). It disconnects the DE1:
     * Crema's stops need that link while espresso, steam, water or a flush
     * runs, and a firmware update is written over it.
     */
    private fun eraseRefusal(): String? = when {
        firmwareHolds() -> ERASE_WHILE_UPDATING
        holdsDe1Link() && (_ui.value.machineStateName?.isAppStartedFlow() == true ||
            runCatching { bridge.disconnectNeedsConfirm() }.getOrDefault(false)) -> ERASE_WHILE_RUNNING
        else -> null
    }

    /** This device itself is linked to the DE1 now. Not after a drop (the core
     *  keeps the shot open for a reconnect), nor on a remote, whose DE1 is its
     *  hub's and stays connected there. */
    private fun holdsDe1Link(): Boolean =
        _ui.value.multiDevice.proxyRole != "secondary" && ble.state.value == De1BleManager.State.READY

    /**
     * Erase's share of the paired devices (#1152): the DE1, both scales, the
     * grinder and the milk thermometer are forgotten and disconnected, or a
     * later save would write their addresses back. Every companion
     * association goes, and so does what Crema remembers having asked.
     */
    private fun forgetAllDevices() {
        presence.cancelNearbySetup()
        settings.eraseDeviceValues()
        lane.route("Dose fill") { bridge.setDoseFillEnabled(_ui.value.doseScale.fillBrew) }
        bridge.setDoseCupTareEnabled(_ui.value.doseScale.tareCup)
        lane.route("Avoid Auto") { bridge.setDoseAvoidAutoEnabled(_ui.value.doseScale.avoidAuto) }
        scalePairing.cancel()
        connection.forgetScale()
        doseConnection.disconnect(forget = true)
        grinderController.forget()
        thermometerController.forget()
        forgetDe1Now()
        companion.removeAll()
        refreshCompanion()
    }

    /** What [eraseAll] settles on the Main thread for its disk half: the fresh
     *  maintenance log, and the restore leftovers there were when it started. */
    private class EraseFrom(val freshMaintenance: coffee.crema.core.MaintenanceState, val restoreLeftovers: List<java.io.File>)

    /** Test seam: runs between Erase's history erase and the rest of its disk half (#760). */
    @androidx.annotation.VisibleForTesting
    internal var eraseHeldForTest: suspend () -> Unit = {}

    /**
     * [eraseAll]'s disk half, every store and copy, then the notice. Under
     * [coffee.crema.persist.StoreLock]: a ViewModel built meanwhile (a quick
     * leave-and-return) loads after it, and its restore lands after it,
     * never into the half it hasn't reached yet (review-947 follow-up 1).
     */
    private suspend fun eraseStored(from: EraseFrom) {
        val left = coffee.crema.persist.StoreLock.mutex.withLock { eraseStoredLocked(from) }
        if (left.isNotEmpty()) appendLog("Erase: couldn't delete ${left.joinToString()}")
        notifyUser(eraseNotice(left))
    }

    /** [eraseStored] under the lock: each of the registry's erase calls in order, then
     *  every copy left in `filesDir`. What couldn't be deleted. */
    private suspend fun eraseStoredLocked(from: EraseFrom): List<String> {
        coffee.crema.persist.Stores.takeEraseLeft()
        val stayed = mutableListOf<String>()
        for (eraser in coffee.crema.persist.Store.erasers) {
            stayed += eraseOne(eraser, from)
            if (eraser == LIBRARY_ERASERS.last()) eraseHeldForTest()
        }
        return kotlinx.coroutines.withContext(Dispatchers.IO) {
            // A store file an erase call left reports itself too (#1015): once.
            val left = coffee.crema.persist.Stores.takeEraseLeft().filterNot { n -> stayed.any { it == n || it.endsWith("/$n") } }
            (stayed + left + coffee.crema.persist.SafeFile.eraseCopiesIn(getApplication<Application>().filesDir)).distinct()
        }
    }

    /** One of Erase all data's calls ([coffee.crema.persist.Eraser]): what it couldn't delete. */
    private suspend fun eraseOne(eraser: coffee.crema.persist.Eraser, from: EraseFrom): List<String> {
        val none = emptyList<String>()
        return when (eraser) {
            coffee.crema.persist.Eraser.RECIPE_CAPTURES, coffee.crema.persist.Eraser.BEAN_LIBRARY,
            coffee.crema.persist.Eraser.SHOT_HISTORY, coffee.crema.persist.Eraser.CUSTOM_PROFILES,
            coffee.crema.persist.Eraser.PINNED_PROFILES, coffee.crema.persist.Eraser.HIDDEN_PROFILES,
            coffee.crema.persist.Eraser.DELETED_SHOTS, coffee.crema.persist.Eraser.PROFILE_USE,
            coffee.crema.persist.Eraser.BEAN_PHOTOS, coffee.crema.persist.Eraser.SHOT_DIAG,
            coffee.crema.persist.Eraser.SHOT_CAPTURES,
            -> library.eraseStored(eraser)
            coffee.crema.persist.Eraser.RECIPES -> none.also { guided.eraseStoredData() }
            coffee.crema.persist.Eraser.SETTINGS -> none.also { settings.erase() }
            coffee.crema.persist.Eraser.WAKE_ALARM -> kotlinx.coroutines.withContext(Dispatchers.IO) {
                if (coffee.crema.headless.WakeAlarms.erase(getApplication())) none else listOf(coffee.crema.headless.WakeAlarms.FILE)
            }
            coffee.crema.persist.Eraser.MAINTENANCE -> none.also { maintenance.eraseStored(from.freshMaintenance) }
            coffee.crema.persist.Eraser.SAW_MODEL -> none.also { sawModelStore.erase() }
            coffee.crema.persist.Eraser.FLOW_CALIBRATION -> none.also { flowCalibrationStore.erase() }
            coffee.crema.persist.Eraser.WARMUP_MODEL -> none.also { warmupModelStore.erase() }
            coffee.crema.persist.Eraser.MILK_LEAD -> none.also { milkLeadStore.erase() }
            coffee.crema.persist.Eraser.MILK_STOP -> none.also { milkStopStore.erase() }
            coffee.crema.persist.Eraser.STEAM_CALIBRATION -> none.also { steamCalibrationStore.erase() }
            coffee.crema.persist.Eraser.CUP -> none.also { cupStore.erase() }
            // Sign-ins are personal data too (review 05 P2-1), and so are the
            // sync logs, settings and cursors (final review 04 P3-3).
            coffee.crema.persist.Eraser.VISUALIZER -> none.also { visualizer.eraseAll() }
            coffee.crema.persist.Eraser.DECENT -> none.also { decent.eraseAll() }
            coffee.crema.persist.Eraser.DRIVE -> none.also { drive.eraseAll() }
            coffee.crema.persist.Eraser.MQTT -> mqtt.eraseStored()
            // The relay key store, relay-lost/ and the v3 pairing file (SR-3a).
            coffee.crema.persist.Eraser.RELAY -> none.also { proxy.eraseRelayData() }
            coffee.crema.persist.Eraser.SCREENSAVER -> saver.eraseLocked()
            coffee.crema.persist.Eraser.WIDGET -> coffee.crema.widget.WidgetStore.erase(getApplication())
            coffee.crema.persist.Eraser.WATER_TRIAL -> none.also { kotlinx.coroutines.withContext(Dispatchers.IO) {
                // Also what a nightly left behind, in a build without the trial.
                waterTrial?.erase() ?: java.io.File(getApplication<Application>().filesDir, coffee.crema.diag.WaterTrialLog.DIR).deleteRecursively()
            } }
            coffee.crema.persist.Eraser.BLE_CAPTURES -> none.also { kotlinx.coroutines.withContext(Dispatchers.IO) { bleRecorder.eraseCaptures() } }
            coffee.crema.persist.Eraser.RESTORE_STAGE -> eraseRestoreLeftovers(from.restoreLeftovers)
            coffee.crema.persist.Eraser.TEMP_FILES -> kotlinx.coroutines.withContext(Dispatchers.IO) { eraseTempFiles(getApplication<Application>().cacheDir) }
            coffee.crema.persist.Eraser.CRASH_REPORTS -> kotlinx.coroutines.withContext(Dispatchers.IO) { coffee.crema.diag.CrashReporter.erase(getApplication()) }
        }
    }

    /** Scan for and connect to a scale — delegate of
     *  [ConnectionController.connectScale]. Independent of the DE1. */
    fun connectScale() {
        if (proxy.modeChanging) return
        if (_ui.value.multiDevice.proxyRole == "secondary") connection.connectScale()
        else reconnectOrPairScale(ScaleRole.Cup)
    }

    private fun scaleAssignmentAllowed(): Boolean = devicesHydrated && _ui.value.scaleAssignmentIdle() &&
        _ui.value.multiDevice.proxyRole != "secondary" && !firmwareHolds() && !proxy.modeChanging &&
        !runCatching { bridge.disconnectNeedsConfirm() }.getOrDefault(true)

    private fun scalePairingAllowed(): Boolean = scaleAssignmentAllowed() &&
        _ui.value.multiDevice.proxyRole != "secondary" && _ui.value.bluetoothOn && !firmwareHolds() && !proxy.modeChanging

    /** User pairing: a bounded shared scan, then an explicit role/device choice.
     * The remote's scale attach is still roster-driven, not local discovery. */
    fun pairScale(role: ScaleRole) {
        if (proxy.modeChanging) return
        if (_ui.value.multiDevice.proxyRole == "secondary") {
            if (role == ScaleRole.Cup) connectScale()
            return
        }
        if (scalePairing.state.value != null || scalePairing.pending) return
        val manager = if (role == ScaleRole.Cup) scale else doseScale
        if (!scalePairingAllowed()) {
            notifyUser("Scale pairing is not available right now. Try again in a moment.")
            return
        }
        scalePairing.begin(role, manager.supportedScaleNamePrefixes())
    }

    internal fun rescanScales(session: Long) {
        val state = scalePairing.state.value?.takeIf { it.session == session } ?: return
        scalePairing.cancel()
        pairScale(state.role)
    }

    internal fun cancelScalePairing(session: Long) {
        if (scalePairing.state.value?.session == session) scalePairing.cancel()
    }

    /** Disconnect the scale — delegate of [ConnectionController.disconnectScale]. */
    fun disconnectScale() {
        scalePairing.cancelRole(ScaleRole.Cup)
        connection.disconnectScale()
    }

    // ── Connected grinder — see [GrinderController] ─────────────────────────

    /** Devices → Grinder → Connect: scan for a grinder. */
    fun connectGrinder() = grinderController.connect()

    /** Devices → Grinder → Disconnect. */
    fun disconnectGrinder() = grinderController.disconnect()

    /** Devices → Grinder → Forget: stop auto-connecting the remembered grinder. */
    fun forgetGrinder() = grinderController.forget()

    /** "Reconnect" on the grinder card (after it stopped sending data). */
    fun reconnectGrinder() = grinderController.reconnect()

    /** Brew's grinder menu: "Pause following" for this session, or resume. */
    fun pauseGrinderFollowing(paused: Boolean) = grinderController.pauseFollowing(paused)

    /** "Retry now" on the grinder card. */
    fun retryGrinder() = grinderController.kickReconnect(coffee.crema.ble.ReconnectTrigger.USER_RETRY)

    /** "Linked to ‹record›": link the connected grinder to grinder record [id]; null unlinks. */
    fun linkConnectedGrinder(id: String?) = grinderController.link(id)

    /** "Add Motto 80 to your grinders": add it from the catalogue and link it. */
    fun addConnectedGrinder() = grinderController.addAndLink()

    // ── Milk thermometer — see [ThermometerController] ──────────────────────

    /** Scan for a milk thermometer and connect it (#853). */
    fun connectThermometer() = thermometerController.connect()

    /** Drop the thermometer's link, keeping it remembered. */
    fun disconnectThermometer() = thermometerController.disconnect()

    /** "Retry now" while it reconnects. */
    fun retryThermometer() = thermometerController.kickReconnect(coffee.crema.ble.ReconnectTrigger.USER_RETRY)

    /** Forget the thermometer: it stops connecting by itself. */
    fun forgetThermometer() = thermometerController.forget()

    // ── Scale — see [ScaleController] ───────────────────────────────────────
    // A setter with a [ScaleRole] sets that scale's; the brew scale's by default.

    /** Set the connected scale's beeper volume (clamped to its range). */
    fun setScaleVolume(level: Int, role: ScaleRole = ScaleRole.Cup) = scaleController.setScaleVolume(level, role)

    /** Set the connected scale's auto-standby timeout, minutes. */
    fun setScaleStandbyMinutes(minutes: Int, role: ScaleRole = ScaleRole.Cup) = scaleController.setScaleStandbyMinutes(minutes, role)

    /** Enable or disable the connected scale's flow smoothing. */
    fun setScaleFlowSmoothing(enabled: Boolean) = scaleController.setScaleFlowSmoothing(enabled)

    /** Enable or disable the connected scale's anti-mistouch. */
    fun setScaleAntiMistouch(enabled: Boolean, role: ScaleRole = ScaleRole.Cup) = scaleController.setScaleAntiMistouch(enabled, role)

    /** Switch the connected scale to display mode [modeId]. */
    fun setScaleMode(modeId: Int, role: ScaleRole = ScaleRole.Cup) = scaleController.setScaleMode(modeId, role)

    /** Select the connected scale's auto-stop mode (0 = flow-stop, 1 = cup-removal). */
    fun setScaleAutoStop(modeId: Int) = scaleController.setScaleAutoStop(modeId)
    fun setScaleAutoStopFor(targetId: Int, modeId: Int) = scaleController.setScaleAutoStopFor(targetId, modeId)

    /** Set how the connected scale powers on (an id of its `power_on` options). */
    fun setScalePowerOn(id: Int, role: ScaleRole = ScaleRole.Cup) = scaleController.setScalePowerOn(id, role)

    /** "Shot timer on the scale" (#1513): the mode a shot switches a [scale]
     *  (`ShotTimerInfo.scale`) to, an id of its options. */
    fun setScaleTimerMode(scale: String, modeId: Int) {
        editOwnSetting(Setting.SCALE_TIMER_MODES) {
            settings.setScaleTimerMode(scale, modeId)
            machineConfig.pushScaleTimerModes(_ui.value)
        }
    }

    /** "Turn the scale off when the DE1 sleeps", for the brew scale. */
    fun setScaleOffOnSleep(on: Boolean) = editOwnSetting(Setting.SCALE_OFF_ON_SLEEP) {
        _ui.update { it.copy(scales = it.scales.copy(scaleOffOnSleep = on)) }
        machineConfig.pushScaleOffOnSleep(ScaleRole.Cup, on)
        persistPrefs()
    }

    /** The same for the dose scale. */
    fun setDoseScaleOffOnSleep(on: Boolean) = editOwnSetting(Setting.DOSE_SCALE_OFF_ON_SLEEP) {
        _ui.update { it.copy(scales = it.scales.copy(doseScaleOffOnSleep = on)) }
        machineConfig.pushScaleOffOnSleep(ScaleRole.Dose, on)
        persistPrefs()
    }

    /** Have the connected scale offer one of its `offered_modes` or not. */
    fun setScaleModeOffered(id: Int, offered: Boolean, role: ScaleRole = ScaleRole.Cup) = scaleController.setScaleModeOffered(id, offered, role)

    /**
     * Tare the connected scale. Asks the core for the tare bytes, then routes
     * the resulting `Command.WriteScale` through the shared command path so the
     * exact same code handles a manual tare and the core's auto-tare.
     */
    fun tareScale() = machine.execute(MachineCommand.TareScale)

    /** Tare the dose scale (#667): this device's core, or the hub's from a remote. */
    fun tareDoseScale() = machine.execute(MachineCommand.TareDoseScale)

    /** A tap on Brew's weight, or its picker's "Tare now", in a profile and a recipe: what the
     *  core's one rule says now (`weight_tile_tap`). */
    fun tapWeight(role: ScaleRole) {
        val tap = weightTileTap(ui.value.weightTileInput(role))
        when (tap.act) {
            WeightTileAct.Tare -> if (role == ScaleRole.Dose) tareDoseScale() else tareScale()
            WeightTileAct.Shot, WeightTileAct.HotWater -> scaleController.sayTareRefused(hotWater = tap.act == WeightTileAct.HotWater)
            WeightTileAct.Recipe -> tap.message?.let(::notifyUser)
            WeightTileAct.Nothing -> Unit
        }
    }

    /** Say why a tap on the weight sent no tare: a shot, or hot water. */
    fun sayTareRefused() = scaleController.sayTareRefused(hotWater = ui.value.machineStateName == coffee.crema.core.MachineState.HotWater)

    /** Pick the vessel on [role]'s scale by hand, or none with null (#670). A remote asks its
     *  hub, and shows the pick once the hub sends it (#677). */
    fun pickContainer(role: coffee.crema.core.ScaleRole, containerId: String?) =
        if (_ui.value.vesselsHere) scaleController.pickContainer(role, containerId)
        else machine.execute(MachineCommand.PickContainer(role, containerId))

    /** The steady weight on [role]'s scale, grams, or null while it moves (#670). */
    fun steadyWeightG(role: coffee.crema.core.ScaleRole): Float? = scaleController.steadyWeightG(role)

    /** Save the Containers sheet over container [id], or as a new one; null when saved, else why not. */
    fun saveContainer(id: String?, draft: coffee.crema.core.ContainerDraft): String? = library.saveContainer(id, draft)

    /** Delete a container; one on a scale now clears. */
    fun deleteContainer(id: String) = library.deleteContainer(id)

    /** Brew's "Pause following" / "Resume following" (#665): the dose
     *  scale's steady weight stops filling the dose for today. This
     *  device's own follow; a remote shows the hub's. */
    fun setDoseFollowPaused(paused: Boolean) {
        if (_ui.value.multiDevice.proxyRole == "secondary") return
        lane.route("Dose follow pause") { bridge.setDoseFollowPaused(paused) }
    }

    /**
     * Ask the core which scale Brew's weight chip follows (#665, Option A)
     * and keep it in the live readouts. On the core lane: from the 1 s tick
     * (which catches the 30 s after-shot edge) and each cup-scale reading.
     * A remote passes its hub's relayed dose follow status.
     */
    internal fun refreshWeightChip() {
        val ui = _ui.value
        val relayed = if (ui.multiDevice.proxyRole == "secondary") ui.doseFollow?.status?.string else null
        val shows = runCatching {
            json.decodeFromString(
                coffee.crema.core.WeightChipView.serializer(),
                bridge.weightChip(SystemClock.elapsedRealtime().toULong(), ui.runIsLive, ui.asksTare, relayed),
            ).shows
        }.getOrNull() ?: return
        if (_live.value.weightChip != shows) _live.update { it.copy(weightChip = shows) }
    }

    /** The Dose stepper's action (#665): pause or resume following, the
     *  or the one-scale offer. */
    fun onDoseStepperAction(action: DoseStepperAction) = when (action) {
        DoseStepperAction.Pause -> setDoseFollowPaused(true)
        DoseStepperAction.Resume -> setDoseFollowPaused(false)
        is DoseStepperAction.UseCupWeight -> useCupWeightAsDose()
    }

    /** Brew's one-scale "Use 18.3 g as dose" (#665): the cup scale's steady
     *  weight, as the core offers it, becomes this cup's dose. */
    fun useCupWeightAsDose() {
        if (_ui.value.multiDevice.proxyRole == "secondary") return
        // When it was tapped, not when its turn on the lane comes.
        val at = android.os.SystemClock.elapsedRealtime().toULong()
        val wall = System.currentTimeMillis().toULong()
        lane.route("Use cup weight as dose") { bridge.useCupWeightAsDose(at, wall) }
    }

    /** Connect a dose scale beside the cup scale (#665): a scan that passes
     *  over the cup scale. */
    fun connectDoseScale() {
        if (_ui.value.multiDevice.proxyRole == "secondary" || proxy.modeChanging || scalePairing.pending) return
        if (doseConnection.state.value.rememberedAddress != null) doseConnection.connectRemembered()
        else pairScale(ScaleRole.Dose)
    }

    fun reconnectOrPairScale(role: ScaleRole) {
        if (proxy.modeChanging || scalePairing.pending) return
        if (role == ScaleRole.Dose) { connectDoseScale(); return }
        if (_ui.value.multiDevice.proxyRole == "secondary") connectScale()
        else if (connection.state.value.rememberedScaleAddress != null) connection.connectRememberedScale()
        else pairScale(role)
    }

    /** Disconnect without changing the remembered dose assignment. */
    fun disconnectDoseScale() {
        if (_ui.value.multiDevice.proxyRole == "secondary") return
        scalePairing.cancelRole(ScaleRole.Dose)
        _ui.update { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(caps = null, settings = DoseScaleSettings(), battery = null, model = null, lastPress = null))) }
        doseConnection.disconnect(forget = false)
    }

    /** "Fill Brew's dose" on the Dose card: off, the dose scale only shows a weight. */
    fun setDoseScaleFillBrew(on: Boolean) {
        _ui.update { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(fillBrew = on))) }
        lane.route("Dose fill") { bridge.setDoseFillEnabled(on) }
        persistPrefs()
    }

    /** "Tare a dosing cup" (#1526): the core tares one it recognises on the dose scale. */
    fun setDoseScaleTareCup(on: Boolean) {
        _ui.update { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(tareCup = on))) }
        bridge.setDoseCupTareEnabled(on)
        persistPrefs()
    }

    /** "Avoid Auto when dosing": the core switches the dose scale out of its
     *  automatic mode when it connects, and now if it is connected. */
    fun setDoseScaleAvoidAuto(on: Boolean) {
        _ui.update { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(avoidAuto = on))) }
        lane.route("Avoid Auto") { bridge.setDoseAvoidAutoEnabled(on) }
        persistPrefs()
    }

    /** Beep [role]'s scale (locate / test tone). */
    fun beepScale(role: ScaleRole = ScaleRole.Cup) = scaleController.beepScale(role)

    /** Power [role]'s scale off. */
    fun powerOffScale(role: ScaleRole = ScaleRole.Cup) = scaleController.powerOffScale(role)

    /** Clear the scale's tracked peak + final weight (Scale page "Reset peak"). */
    fun resetScalePeaks() = scaleController.resetScalePeaks()

    /** Start the connected scale's built-in timer. */
    fun startScaleTimer() = scaleController.startScaleTimer()

    /** Stop the connected scale's built-in timer (Devices › Scale's timer toggle). */
    fun stopScaleTimer() = scaleController.stopScaleTimer()

    /** Reset the connected scale's built-in timer to zero. */
    fun resetScaleTimer() = scaleController.resetScaleTimer()

    /**
     * "Send logs to Decent support", step 1: what would go — the same text as
     * Copy diagnostics (app, device, the recent event log, any Rust panic, the
     * last shot's trail) in de1app's `applog_upload` body — or why it can't.
     */
    fun appLogPlan(): Result<DecentSync.AppLogPlan> = decent.appLogPlan(
        log = coffee.crema.diag.CrashReporter.diagnostics(getApplication()),
        fromMs = coffee.crema.diag.DiagLog.oldestAtMs(),
        appVersion = coffee.crema.BuildConfig.VERSION_NAME,
        buildBody = { coffee.crema.core.decentApplogBodyJson(it) },
    )

    /** Step 2, once the user confirmed what goes: one POST. */
    fun sendAppLog(plan: DecentSync.AppLogPlan) = decent.sendAppLog(plan)

    private fun appendLog(line: String) {
        val stamped = fmt("%s  %s", 
            android.text.format.DateFormat.format("HH:mm:ss", System.currentTimeMillis()),
            line,
        )
        // Mirror into the crash-report ring buffer — it outlives the UI's
        // eventLog (which dies with the process). See coffee.crema.diag.DiagLog.
        coffee.crema.diag.DiagLog.add(stamped)
        // Built INSIDE the atomic update: appendLog runs from Main, the core
        // lane and the firmware scope at once, and a read outside the update
        // dropped concurrent lines (or resurrected a just-cleared log).
        _live.update { it.copy(eventLog = prependLogLine(it.eventLog, stamped, MAX_LOG_LINES)) }
    }

    /** Set by the session owner just before it clears this VM at the end of
     *  a headless window ([coffee.crema.SessionEnd.HeadlessDone]): nobody
     *  quit, so [onCleared] skips sleep-on-quit. Main thread. */
    private var quitSleepSkipped = false

    /** See [quitSleepSkipped]. */
    internal fun skipQuitSleepOnClear() {
        quitSleepSkipped = true
    }

    override fun onCleared() {
        scalePairing.cancel()
        recipeRun.close()
        library.closeRecipeRoute()
        // Quit path (sleep-on-quit): a swipe-away finishes the activity, which
        // ends the session (CremaApplication.endSession(Quit)) and clears this
        // VM ~400 ms before the OS kills the process, so this is the reliable
        // place to fire. A destroy that isn't a finish no longer clears it.
        // viewModelScope is ALREADY cancelled here (lifecycle 2.x closes it
        // before calling onCleared), so the handler's write runs on
        // ProcessScope, and the BLE teardown below waits (bounded) for it:
        // closing the link first would drop it.
        // If the service's onTaskRemoved fired first, fire() hands back the
        // write it started, so the wait covers that one too.
        val quitWrite = if (quitSleepSkipped) null else QuitSleep.fire()
        // A window cut short by a quit: its backstop goes with it.
        if (window.live) coffee.crema.headless.WindowActionReceiver.cancelBackstop(getApplication())
        // Unregister the power receiver + stop the keep-alive service (#65).
        bgConnection.close()
        // The widget stops showing this session's machine (#824).
        if (coffee.crema.widget.WidgetStore.placed.value) {
            coffee.crema.widget.WidgetStore.post { coffee.crema.widget.WidgetStore.disconnected(getApplication()) }
        }
        // The broker hears the connection drop; its will says Crema went offline.
        mqtt.link.closeNow()
        teardownAfterQuitWrite(ProcessScope.main, quitWrite, QUIT_WRITE_BUDGET_MS + QUIT_TEARDOWN_SLACK_MS) {
            presence.clearQuitSleep()
            // Adapter watcher off, scans cancelled, both device links down…
            connection.close()
            doseConnection.close()
            grinderController.close()
            thermometerController.close()
            // The recorder is process-scoped: don't let it pin this VM.
            coffee.crema.diag.ReconnectTimelines.recorder.releaseOnFinished(timelineLogHook)
            // Close the transport last — it unregisters the Nordic environment's
            // Bluetooth receiver and tears down the central manager. The managers'
            // disconnect() calls above are fire-and-forget coroutines; closing the
            // transport also cancels its scope, so any in-flight disconnect ends.
            proxy.close()
        }
        // The Visualizer retry queue's network callback and tick (F17): the
        // app normally leaves the foreground first, but don't rely on it.
        visualizer.onForegroundChanged(false)
        // The HTTP clients (viewModelScope is already cancelled, so no
        // Visualizer / Decent call is still in flight). They sit on the
        // shared, process-lifetime OkHttp engine, which stays up.
        visualizerClient.close()
        decentClient.close()
    }

    internal companion object {
        /** The live libraries reach the history index this long after their last change: a bean edit's burst writes once. */
        const val LIVE_SETTLE_MS = 250L

        /** An editor waits this long for the hot water's count to be off. */
        const val WATER_HOLD_MS = 4_000L

        /** How long a Start or a Next waits for a change of this cup made just before it. */
        const val START_WAIT_MS = 1_000L
        const val START_DROPPED = "That didn\u2019t go through. Tap again."

        /** What Erase all data tells: done, or that some of it stayed, as the web's factory reset does (#428). */
        fun eraseNotice(left: List<String>): String =
            if (left.isEmpty()) {
                ERASED
            } else {
                "Erase all data couldn't delete ${left.size} " + (if (left.size == 1) "file" else "files") +
                    ", so some Crema data is still on this device. Run Erase all data again."
            }

        const val ERASED = "Erased all Crema data on this device"

        /** Erase refused while the DE1 runs (#1152). */
        const val ERASE_WHILE_RUNNING = "The DE1 is running, so nothing was erased. Try again when it's done."

        /** Erase refused while a firmware update holds the DE1's link (#1152). */
        const val ERASE_WHILE_UPDATING = "A firmware update is running, so nothing was erased. Try again when it's done."

        /** An older pick's restore found the device changed after a newer pick (#413). */
        const val PICK_AGAIN = "That backup changed while restoring; pick it again."

        /** An older pick finished reading after a newer pick got to its report or ran (#425). */
        const val OLDER_PICK = "A newer restore is under way; nothing was changed from the earlier pick."

        /**
         * Move a Drive [download] to [dest], its pick's stage, or copy it there
         * if it can't move: either way the download goes, even when the copy
         * fails (#425). Internal for tests.
         */
        internal fun adoptDownload(download: java.io.File, dest: java.io.File) {
            if (download.renameTo(dest)) return
            try {
                download.copyTo(dest, overwrite = true)
            } finally {
                download.delete()
            }
        }

        /** The stores a backup's counts can't see: when one is newly kept aside
         *  as damaged, Drive keeps the daily backup from before it ([coffee.crema.persist.Store.drivePin]). */
        val PRE_DAMAGE_STORES: List<String> get() = coffee.crema.persist.Store.drivePinFiles

        /**
         * Tests set this before building a VM to hold its startup load until
         * they complete it, so they can act while the prefs are still unloaded
         * (the load may otherwise finish inside the constructor). Null in the
         * app: nothing waits.
         */
        @androidx.annotation.VisibleForTesting
        @Volatile internal var holdStartupLoad: kotlinx.coroutines.Deferred<Unit>? = null

        /** Test seam: holds Try again between reading a store and reloading it. */
        @Volatile internal var holdStoreReload: (suspend () -> Unit)? = null

        private const val MAX_LOG_LINES = 200

        /** Grace past [QUIT_WRITE_BUDGET_MS] before onCleared's deferred BLE
         *  teardown runs anyway (the write's own timeout normally fires first). */
        private const val QUIT_TEARDOWN_SLACK_MS = 250L
    }
}

/** These UI settings as the shared [CommonSettings] (via [AppPrefs], whose
 *  mapping is the canonical one) — what [MachineConfigController.pushCoreInputs] hands
 *  the core. */
internal fun MainUiState.commonSettings(): CommonSettings = AppPrefs(
    themeMode = themeMode,
    maxShotDurationS = maxShotDurationS,
    autoTare = autoTare,
    stopOnWeight = stopOnWeight,
    volumeStopWithScale = volumeStopWithScale,
    flowEstimateStop = flowEstimateStop,
    waterAfterShot = waterAfterShot,
    steamFromMilk = steamFromMilk,
    steamLearnFromStops = steamLearnFromStops,
    requireScale = requireScale,
    steamEco = steamEco,
    steamTwoTap = steamTwoTap,
    fanThresholdC = fanThresholdC,
    usbChargingMode = usbChargingMode,
    preFlush = preFlush,
    steamPurge = steamPurge,
    weightUnit = weightUnit,
    tempUnit = tempUnit,
    pressureUnit = pressureUnit,
    volumeUnit = volumeUnit,
    waterLevelUnit = waterLevelUnit,
    waterWarnMl = waterWarnMl,
    waterRefillPointMm = waterRefillPointMm,
    chartChannels = chartChannels,
    keepScreenOnBrew = keepScreenOnBrew,
    brewCueSound = brewCueSound,
    brewCueHaptics = brewCueHaptics,
    grindAutoSave = grindAutoSave,
    grinderInDevices = grinderInDevices,
    grinderApplySettings = grinderApplySettings,
    scaleButtons = scaleButtons,
    scaleTimerModes = scaleTimerModes,
    scaleOffOnSleep = scaleOffOnSleep,
    doseScaleOffOnSleep = doseScaleOffOnSleep,
    showButtonFeedback = showButtonFeedback,
    smoothPressure = smoothPressure,
    graphBehind = graphBehind,
    idleSleepMin = idleSleepMin,
    machineSchedule = machineSchedule,
    grinderModel = grinderModel,
    baristaName = baristaName,
    showDebugPanel = showDebugPanel,
    defaultDoseG = defaultDoseG,
    defaultRatio = defaultRatio,
    defaultBrewTempC = defaultBrewTempC,
    defaultPreinfuseS = defaultPreinfuseS,
    qcSteamTimeS = qcSteamTimeS,
    qcSteamFlowMlS = qcSteamFlowMlS,
    qcSteamTempC = qcSteamTempC,
    qcHotWaterTempC = qcHotWaterTempC,
    qcHotWaterVolumeMl = qcHotWaterVolumeMl,
    qcHotWaterMode = qcHotWaterMode,
    qcHotWaterTimeS = qcHotWaterTimeS,
    qcHotWaterTimeNoLimit = qcHotWaterTimeNoLimit,
    qcHotWaterRatio = qcHotWaterRatio,
    qcFlushTimeS = qcFlushTimeS,
    qcFlushTempC = qcFlushTempC,
    webhookEnabled = webhooks.enabled,
    webhookUrl = webhooks.url,
    webhookEvents = webhooks.events,
).toCommonSettings()
