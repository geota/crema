package coffee.crema.ui

import coffee.crema.core.ConfirmAction
import coffee.crema.core.ConfirmQuestion
import android.Manifest
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import android.content.pm.PackageManager
import android.view.WindowManager
import android.os.Bundle
import coffee.crema.SessionEnd
import coffee.crema.SessionMode
import coffee.crema.SessionOwner
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.Alignment
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.TextButton
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SnackbarHostState
import coffee.crema.ui.components.CremaMessageHost
import coffee.crema.ui.components.forgetDeviceText
import coffee.crema.ui.components.ScaleButtonPillHost
import coffee.crema.ui.components.LocalMessageAnchors
import coffee.crema.ui.components.MessageAnchors
import coffee.crema.ui.components.showDiscardMessage
import coffee.crema.ui.components.showActionMessage
import coffee.crema.ui.components.showCupUndoMessage
import coffee.crema.ui.components.showUndoMessage
import coffee.crema.ui.components.showKeptAsideMessage
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.collectLatest
import android.os.SystemClock
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.launch
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.ModeInfo
import coffee.crema.core.RangeCapability
import coffee.crema.ui.phone.PhoneBeanEditScreen
import coffee.crema.ui.phone.PhoneBeansScreen
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.phone.PhoneHistoryScreen
import coffee.crema.ui.phone.PhoneNavHost
import coffee.crema.ui.phone.PhoneProfileEditScreen
import coffee.crema.ui.phone.PhoneProfilesScreen
import coffee.crema.ui.phone.PhoneRoasterEditScreen
import coffee.crema.ui.phone.PhoneScaleScreen
import coffee.crema.ui.phone.PhoneSettingsScreen
import coffee.crema.ui.phone.TabletDevicesSheet
import coffee.crema.ui.phone.rememberDevicesSheetOpen
import coffee.crema.ui.phone.grinderDeviceHooks
import coffee.crema.ui.screens.BeanEditScreen
import coffee.crema.ui.screens.BeansScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.components.CremaConfirmDialog
import coffee.crema.ui.components.SaverOverlay
import coffee.crema.ui.components.RefusedStoresBanner
import coffee.crema.ui.components.RemoteStatusChip
import coffee.crema.ui.screens.ChartExpandOverlay
import coffee.crema.ui.screens.ExpandedChart
import coffee.crema.ui.screens.LocalChartExpander
import coffee.crema.ui.screens.HistoryScreen
import coffee.crema.ui.screens.ProfileEditScreen
import coffee.crema.ui.screens.ProfilesScreen
import coffee.crema.ui.screens.ScaleScreen
import coffee.crema.ui.screens.SettingsScreen
import coffee.crema.ui.screens.CrashRecoveryScreen
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.diag.CrashReporter
import coffee.crema.diag.SafeMode

/**
 * The app's current single screen: a Connect button and a live readout of the
 * events the Rust core decodes from the DE1's BLE notifications. This is the
 * Phase-0 FFI/BLE proof-of-concept screen; future screens re-flow by window
 * size class (see README "Structure").
 */
/** [MainActivity]'s saved flag: the crash-recovery gate was passed. */
private const val KEY_GATE_PASSED = "coffee.crema.gatePassed"

class MainActivity : ComponentActivity() {

    /** The session lives in the Application, not this activity's view model
     *  store: a destroy that isn't a quit (system reclaim, "Don't keep
     *  activities") must not end it. Built lazily, as `by viewModels()` was. */
    private val sessions: SessionOwner get() = application as SessionOwner
    @get:androidx.annotation.VisibleForTesting
    internal val viewModel: MainViewModel by lazy(LazyThreadSafetyMode.NONE) { sessions.session(SessionMode.Activity) }

    /** Only a real finish quits: a swipe from recents, or back on the root
     *  activity where the platform finishes it (it did on an API 37
     *  emulator, as for other apps, though Android 12 documents moving the
     *  task back). It ends the session, whose teardown runs sleep-on-quit,
     *  as the activity's own store did before. A destroy
     *  without finishing (reclaim, "Don't keep activities") or for a
     *  configuration change leaves the session running. */
    override fun onDestroy() {
        if (isFinishing && !isChangingConfigurations) sessions.endSession(SessionEnd.Quit)
        super.onDestroy()
    }

    // Returning to the foreground is activity for the idle-sleep timer
    // ("Sleep after"): onStart restarts it. onStop is not activity — the
    // core's timer keeps counting in the background while the process lives.
    override fun onStart() {
        super.onStart()
        // Revive the quit watcher on every foreground entry: only a RUNNING
        // service receives onTaskRemoved (the swipe-away signal sleep-on-quit
        // rides), and the system stops idle background services — so each
        // return to the foreground re-arms it. Cheap no-op when it's alive.
        runCatching { startService(android.content.Intent(this, QuitSleepService::class.java)) }
        // Behind the crash-recovery screen nothing touches the session: the
        // gate replays this once it opens ([passGate]).
        if (gatePassed) enterForeground()
    }

    /** In front, over another app or beside it: the clipboard can be read again. */
    override fun onTopResumedActivityChanged(isTopResumedActivity: Boolean) {
        super.onTopResumedActivityChanged(isTopResumedActivity)
        if (isTopResumedActivity && gatePassed) viewModel.clearCopiedPassword()
    }

    override fun onUserInteraction() {
        super.onUserInteraction()
        if (gatePassed) viewModel.noteDisplayActivity()
    }

    override fun onStop() {
        if (gatePassed) leaveForeground()
        super.onStop()
    }

    /** The activity is in front: what onStart tells the session. */
    private fun enterForeground() {
        viewModel.setAppForeground(true)
        // Local network access may have been changed in Settings meanwhile.
        viewModel.refreshLocalNetwork()
        // Returning from the Drive consent Custom Tab with the handshake still
        // pending means Google never redirected back — it showed an error page
        // in the browser instead. Say so, rather than leaving the tap silent
        // (geota/crema#45). Self-gating: a no-op when no handshake is in flight.
        viewModel.drive.notePossibleAbandon()
        // While on screen, Drive sign-in can open Google Play services' consent
        // screen, or the browser when it falls back from it (#336).
        viewModel.drive.attachHost(driveSignInHost)
    }

    /** The activity left the front: what onStop tells the session. */
    private fun leaveForeground() {
        viewModel.drive.detachHost(driveSignInHost)
        viewModel.setAppForeground(false)
    }

    /**
     * Past the crash-recovery gate: the session may be built. False while the
     * recovery screen shows after a crash or a boot that didn't stabilise, so
     * nothing builds the session (whose startup loads the prefs and
     * auto-connects) before the user resets the device or continues. Compose
     * state: the content switches on it. Saved, as the recovery screen's
     * dismissal was.
     */
    private var gatePassed by mutableStateOf(false)

    /** An OAuth redirect that arrived behind the recovery screen; handled at [passGate]. */
    private var pendingCallback: Intent? = null

    /** A Settings section to open once (the remote status chip, a Descale
     *  due tap); each shell clears it when shown. */
    private var settingsSection by mutableStateOf<String?>(null)

    /** The user left the recovery screen: build the session, deliver what
     *  waited, and, if the activity is already started, enter the foreground
     *  as onStart would have. */
    @androidx.annotation.VisibleForTesting
    internal fun passGate() {
        if (gatePassed) return
        gatePassed = true
        pendingCallback?.let { pending ->
            pendingCallback = null
            handleVisualizerCallback(pending)
            handleDriveCallback(pending)
            handleNoticeOpen(pending)
        }
        if (lifecycle.currentState.isAtLeast(androidx.lifecycle.Lifecycle.State.STARTED)) enterForeground()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(KEY_GATE_PASSED, gatePassed)
    }

    /** Google Play services' Drive consent screen (`play` builds); its result goes back to Drive sign-in. */
    private val driveConsentLauncher = registerForActivityResult(
        ActivityResultContracts.StartIntentSenderForResult(),
    ) { result -> viewModel.drive.handleConsentResult(result.resultCode, result.data) }

    /** What Drive sign-in launches its screens through while this Activity is on screen. */
    private val driveSignInHost = object : coffee.crema.drive.SignInHost {
        override fun openUrl(url: String) {
            startActivity(Intent(Intent.ACTION_VIEW, android.net.Uri.parse(url)))
        }

        override fun launchConsent(consent: android.app.PendingIntent): Boolean = runCatching {
            driveConsentLauncher.launch(androidx.activity.result.IntentSenderRequest.Builder(consent).build())
        }.isSuccess
    }

    /** The system "associate this device" dialog ("Reconnect when nearby"). */
    private val companionAssociator = CompanionAssociator(
        activity = this,
        onAssociated = { device, address, id -> viewModel.onCompanionAssociated(device, address, id) },
        onEnded = { reason -> viewModel.onCompanionSetupEnded(reason) },
    )

    /** Android-12 BLE runtime permissions. */
    private val blePermissions = arrayOf(
        Manifest.permission.BLUETOOTH_SCAN,
        Manifest.permission.BLUETOOTH_CONNECT,
    )

    /**
     * Action to run once BLE permissions are granted. Set by [withBlePermission]
     * before the launcher fires, so the same launcher serves both the DE1 and
     * the scale connect buttons.
     */
    private var pendingPermissionAction: (() -> Unit)? = null

    private val permissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { grants ->
        if (grants.values.all { it }) {
            pendingPermissionAction?.invoke()
        } else {
            // Never silently do nothing (the tablet scale-connect bug): a soft deny
            // can be retried; a permanent deny ("don't ask again") returns denied
            // with no dialog and Android won't re-prompt, so send the user to the
            // app's Settings page where they can grant it.
            val canRetry = blePermissions.any {
                ActivityCompat.shouldShowRequestPermissionRationale(this, it)
            }
            if (canRetry) {
                viewModel.notifyUser("Bluetooth permission is needed to connect — tap Connect again to allow.")
            } else {
                viewModel.notifyUser("Bluetooth is off for Crema — enable Nearby devices in Settings to connect.")
                openAppSettings()
            }
        }
        pendingPermissionAction = null
    }

    /**
     * Local network access (API 37+) for the hub and remotes: the view model
     * asks ([MainViewModel.localNetworkRequests]) and runs the waiting action
     * on the answer. No dialog appears when Nearby devices (Bluetooth) is
     * already allowed: it is the same permission group. An empty result (the
     * request was interrupted) counts as a soft deny.
     */
    private val localNetworkLauncher = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { grants ->
        val granted = grants.isNotEmpty() && grants.values.all { it }
        val canAskAgain = grants.isEmpty() || localNetworkPermissions(android.os.Build.VERSION.SDK_INT).any {
            ActivityCompat.shouldShowRequestPermissionRationale(this, it)
        }
        viewModel.onLocalNetworkResult(granted, canAskAgain)
    }

    /** Full-screen immersive — hide the status + navigation bars (and the Samsung
     *  One UI taskbar); they reappear transiently on an edge swipe. Re-applied on
     *  focus gain because the system restores them after dialogs / the OAuth tab. */
    private fun applyImmersiveMode() {
        WindowCompat.setDecorFitsSystemWindows(window, false)
        WindowInsetsControllerCompat(window, window.decorView).apply {
            hide(WindowInsetsCompat.Type.systemBars())
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) applyImmersiveMode()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        applyImmersiveMode()
        // Crash-recovery / safe-mode gate. Read BEFORE the ViewModel is touched:
        // if the last launch crashed (report) or didn't stabilise (marker — which
        // also catches a native crash the JVM handler can't), show the recovery
        // screen first and DON'T construct the ViewModel, so its startup
        // auto-connect can't re-crash the user into a loop. A live session
        // (a recreate, or a headless window, which checked the same gate)
        // is past it already.
        val crashReport = CrashReporter.pending(this)
        val bootStalled = SafeMode.beginBoot(this)
        gatePassed = sessions.liveSession() != null ||
            savedInstanceState?.getBoolean(KEY_GATE_PASSED) == true ||
            (crashReport == null && !bootStalled)
        // A cold start can itself be the OAuth redirect (process died while
        // the user was in the browser).
        if (gatePassed) {
            handleVisualizerCallback(intent)
            handleDriveCallback(intent)
            // Not again on a recreation: the tap was handled the first time.
            if (savedInstanceState == null) handleNoticeOpen(intent)
        } else {
            pendingCallback = intent
        }
        setContent {
            if (!gatePassed) {
                val recoveryScope = rememberCoroutineScope()
                // Wrap in CremaTheme (defaults to the dark brand scheme) — the gate
                // runs before the ViewModel, so without this the screen falls back
                // to bare Material You (off-brand purple/light).
                CremaTheme {
                    CrashRecoveryScreen(
                        report = crashReport,
                        onReset = {
                            recoveryScope.launch {
                                SafeMode.resetDevices(this@MainActivity)
                                CrashReporter.clear(this@MainActivity)
                                passGate()
                            }
                        },
                        onContinue = {
                            CrashReporter.clear(this@MainActivity)
                            passGate()
                        },
                    )
                }
                return@setContent
            }
            // Past the gate: clear the boot marker once we've run stably for a
            // few seconds — a connect crash happens within the first seconds.
            LaunchedEffect(Unit) {
                kotlinx.coroutines.delay(8_000)
                SafeMode.bootStable(this@MainActivity)
            }
            val ui by viewModel.ui.collectAsStateWithLifecycle()
            // A hub or remote feature needs local network access (API 37+).
            val localNetworkAsk by viewModel.localNetworkRequests.collectAsStateWithLifecycle()
            LaunchedEffect(localNetworkAsk) {
                if (!localNetworkAsk) return@LaunchedEffect
                viewModel.onLocalNetworkRequestShown()
                localNetworkLauncher.launch(localNetworkPermissions(android.os.Build.VERSION.SDK_INT))
            }
            // "Keep connected in the background" → the one-time "nearby" setup:
            // launch the system association dialog.
            LaunchedEffect(ui.companionRequest) {
                val device = ui.companionRequest ?: return@LaunchedEffect
                val address = viewModel.companionTargetAddress(device)
                if (address == null) viewModel.onCompanionSetupEnded("no remembered device")
                else companionAssociator.associate(device, address)
            }
            // Theme mode is a persisted app pref (Settings → Display).
            val darkTheme = when (ui.themeMode) {
                "light" -> false
                "dark" -> true
                else -> isSystemInDarkTheme()
            }
            CremaTheme(darkTheme = darkTheme, forceDark = false) {
                val machineConnected = ui.bleState == De1BleManager.State.READY
                val scaleConnected = ui.scaleState == ScaleBleManager.State.READY
                val onRailConnect: (String) -> Unit = { which ->
                    when (which) {
                        "machine" ->
                            if (machineConnected) viewModel.requestDisconnect()
                            else withBlePermission(viewModel::connect)
                        "scale" ->
                            if (scaleConnected || ui.scaleState.isConnectingScale() || ui.scaleReconnecting) viewModel.disconnectScale()
                            else withBlePermission { viewModel.reconnectOrPairScale(coffee.crema.core.ScaleRole.Cup) }
                        "dose-scale" ->
                            if (ui.doseScale.link == ScaleBleManager.State.READY || ui.doseScale.link.isConnectingScale() || ui.doseScale.reconnecting) viewModel.disconnectDoseScale()
                            else withBlePermission { viewModel.reconnectOrPairScale(coffee.crema.core.ScaleRole.Dose) }
                        "retry-dose-scale" -> viewModel.retryDoseScaleNow()
                        "probe" ->
                            if (ui.thermometer.link == coffee.crema.ble.ThermometerBleManager.State.READY || ui.thermometer.comingUp) viewModel.disconnectThermometer()
                            else withBlePermission(viewModel::connectThermometer)
                        "retry-probe" -> viewModel.retryThermometer()
                        "forget-probe" -> viewModel.forgetThermometer()
                        "choose-scale" -> withBlePermission { viewModel.pairScale(coffee.crema.core.ScaleRole.Cup) }
                        "choose-dose-scale" -> withBlePermission { viewModel.pairScale(coffee.crema.core.ScaleRole.Dose) }
                    }
                }
                // App surface — establishes the espresso background AND a real
                // LocalContentColor (onBackground). Without it, loose icons/text
                // that don't set an explicit colour inherit the CompositionLocal
                // default (Color.Black) → e.g. the editor back arrow read as
                // black-on-brown, and screens without their own background()
                // (Scale) showed the lighter window background.
                // One-shot user feedback (imports / exports / blocked actions) —
                // the web shell's ToastHost equivalent. The VM sets userMessage;
                // we show it and hand it back.
                val snackbarHostState = remember { SnackbarHostState() }
                val snackbarScope = rememberCoroutineScope()
                LaunchedEffect(ui.userMessages) {
                    ui.userMessages.firstOrNull()?.let { msg ->
                        // Dequeue FIRST (changes the key → effect re-fires for the
                        // next message), and show from a scope that survives the
                        // restart — showSnackbar inside the effect would be
                        // cancelled by its own consumption. SnackbarHostState
                        // serialises concurrent shows internally.
                        viewModel.consumeUserMessage()
                        snackbarScope.launch { snackbarHostState.showSnackbar(msg) }
                    }
                }
                // Aborted-shot discard: an ACTION snackbar (Undo) — separate
                // from the plain userMessages queue, which has no action slot.
                LaunchedEffect(ui.discardToastMessage) {
                    val msg = ui.discardToastMessage ?: return@LaunchedEffect
                    // Undo restores the shot; a timeout or the ✕ drops it.
                    snackbarScope.launch {
                        snackbarHostState.showDiscardMessage(
                            msg,
                            onUndo = viewModel::undoDiscardShot,
                            onDrop = viewModel::consumeDiscardToast,
                        )
                    }
                }
                // A Quick Controls Save that updated a profile in place: Undo
                // puts the profile (and the grind it saved) back.
                // A newer Save (with or without an Undo of its own) takes the
                // older message down: its Undo would do nothing (follow-up 3).
                val quickSaveSlot = remember(snackbarScope, snackbarHostState) {
                    coffee.crema.ui.components.UndoMessageSlot(snackbarScope, snackbarHostState, cupUndo = true)
                }
                LaunchedEffect(ui.quickSaveUndo) {
                    quickSaveSlot.follow(ui.quickSaveUndo, onUndo = viewModel::undoQuickSave, onDrop = viewModel::consumeQuickSaveUndo)
                }
                // A recipe updated from a cup (#863): one Undo, the newest update's.
                val recipeUpdateSlot = remember(snackbarScope, snackbarHostState) {
                    coffee.crema.ui.components.UndoMessageSlot(snackbarScope, snackbarHostState)
                }
                val recipeUndo by viewModel.recipeUpdates.undo.collectAsStateWithLifecycle()
                LaunchedEffect(recipeUndo) {
                    recipeUpdateSlot.follow(recipeUndo, onUndo = viewModel.recipeUpdates::undo, onDrop = viewModel.recipeUpdates::dropUndo)
                }
                // What a recipe pick did to the grinder (#861), or why it waits.
                val grinderMessage = remember(snackbarScope, snackbarHostState) {
                    coffee.crema.ui.components.RecipeGrinderMessage(snackbarScope, snackbarHostState)
                }
                val grinderNote = ui.recipeGrinderNote()
                LaunchedEffect(grinderNote) {
                    grinderMessage.follow(grinderNote, onUndo = viewModel::undoGrinderApply, onDone = viewModel::consumeRecipeGrinderNote)
                }
                // A shot taken out of its recipe (#1225): one Undo, the newest one's.
                val takeOutSlot = remember(snackbarScope, snackbarHostState) {
                    coffee.crema.ui.components.UndoMessageSlot(snackbarScope, snackbarHostState)
                }
                val takeOutUndo by viewModel.runTakeOut.undo.collectAsStateWithLifecycle()
                LaunchedEffect(takeOutUndo) {
                    takeOutSlot.follow(takeOutUndo, onUndo = viewModel.runTakeOut::undo, onDrop = viewModel.runTakeOut::drop)
                }
                val takeOutFailed by viewModel.runTakeOut.failed.collectAsStateWithLifecycle()
                LaunchedEffect(takeOutFailed) {
                    val notice = takeOutFailed ?: return@LaunchedEffect
                    snackbarScope.launch {
                        snackbarHostState.showActionMessage(
                            notice.message,
                            "Try again",
                            onAction = { viewModel.runTakeOut.tryAgain(notice.seq) },
                            onDrop = { viewModel.runTakeOut.dropFailed(notice.seq) },
                        )
                    }
                }
                // Flow calibration (#674): a change with Undo (Fixed, Relearn,
                // an Auto change between shots).
                val flowCalUi by viewModel.flowCal.ui.collectAsStateWithLifecycle()
                LaunchedEffect(flowCalUi.undo) {
                    val offer = flowCalUi.undo ?: return@LaunchedEffect
                    snackbarScope.launch {
                        snackbarHostState.showUndoMessage(
                            offer.message,
                            onUndo = {
                                viewModel.flowCal.consumeUndo(offer.seq)
                                if (offer.learnAgain) viewModel.flowCal.learnRetentionAgain()
                                else viewModel.flowCal.undo(offer.profileId)
                            },
                            onDrop = { viewModel.flowCal.consumeUndo(offer.seq) },
                        )
                    }
                }
                // Calibrate steam (#848), opened from Quick Controls, Brew's
                // note and Settings.
                coffee.crema.ui.components.CalibrateSteamSheet(ui, viewModel, wide = windowContentDpSize().width.value >= 840)
                // A milk probe's first reading (#857): may it stop steam?
                coffee.crema.ui.components.ProbeFirstSheet(ui, wide = windowContentDpSize().width.value >= 840, onAllow = viewModel.milkStop::allow)
                // Share a recipe (#862), opened from the editor and a recipe's menu.
                coffee.crema.ui.recipes.RecipeShareSheet(ui, viewModel, wide = windowContentDpSize().width.value >= 840)
                // Import a recipe (#862), opened from the Library.
                coffee.crema.ui.recipes.RecipeImportSheet(viewModel, wide = windowContentDpSize().width.value >= 840)
                // The profile flow sheet and its confirms, opened from
                // Settings, the Brew chip and shot detail.
                coffee.crema.ui.components.FlowCalSheet(
                    flowCalUi,
                    nameOf = { id -> ui.profiles.firstOrNull { it.id == id }?.name ?: "a profile" },
                    remoteNote = "Change on ${ui.remoteHubLabel()}",
                    controller = viewModel.flowCal,
                )
                coffee.crema.ui.components.FlowCalConfirmHost(
                    flowCalUi,
                    onConfirm = viewModel.flowCal::confirm,
                    onDismiss = viewModel.flowCal::dismissConfirm,
                )
                // An Add grinder that found the model already yours offers a
                // second one of it (#488 follow-up 18).
                LaunchedEffect(ui.addAnotherOffer) {
                    val offer = ui.addAnotherOffer ?: return@LaunchedEffect
                    snackbarScope.launch {
                        snackbarHostState.showActionMessage(
                            offer.message,
                            "Add another",
                            onAction = { viewModel.addAnotherGrinder(offer.seq) },
                            onDrop = { viewModel.consumeAddAnotherOffer(offer.seq) },
                        )
                    }
                }
                // A steam / hot water / flush the machine never began (#653):
                // "Try again" asks for it again.
                // The offer going (a flow began) takes the message down.
                val flowRetryShow = remember { arrayOfNulls<kotlinx.coroutines.Job>(1) }
                LaunchedEffect(ui.flowRetryOffer) {
                    flowRetryShow[0]?.cancel()
                    flowRetryShow[0] = null
                    val offer = ui.flowRetryOffer ?: return@LaunchedEffect
                    flowRetryShow[0] = snackbarScope.launch {
                        snackbarHostState.showActionMessage(
                            offer.message,
                            "Try again",
                            onAction = { viewModel.retryFlow(offer.seq) },
                            onDrop = { viewModel.consumeFlowRetryOffer(offer.seq) },
                        )
                    }
                }
                // A saved profile that wasn't loaded (a library save, or one a
                // shot held back; #646, #611): "Load now" asks the core's verdict.
                LaunchedEffect(ui.loadNowOffer) {
                    val offer = ui.loadNowOffer ?: return@LaunchedEffect
                    snackbarScope.launch {
                        snackbarHostState.showActionMessage(
                            offer.message,
                            "Load now",
                            onAction = { viewModel.loadNow(offer.seq) },
                            onDrop = { viewModel.consumeLoadNowOffer(offer.seq) },
                        )
                    }
                }
                // A bag selection that changed the profile, grinder or grind
                // (#488, review F6): one message, one Undo for all of it.
                LaunchedEffect(ui.bagSelectUndo) {
                    val notice = ui.bagSelectUndo ?: return@LaunchedEffect
                    snackbarScope.launch {
                        snackbarHostState.showUndoMessage(
                            notice.message,
                            onUndo = { viewModel.undoBagSelection(notice.seq) },
                            onDrop = { viewModel.consumeBagSelectUndo(notice.seq) },
                        )
                    }
                }
                // A profile pick that cleared this cup's changes (#662), with Undo.
                LaunchedEffect(ui.cupPickUndo) {
                    val notice = ui.cupPickUndo ?: return@LaunchedEffect
                    snackbarScope.launch {
                        snackbarHostState.showCupUndoMessage(
                            notice.message,
                            onUndo = { viewModel.undoCupPick(notice.seq) },
                            onDrop = { viewModel.consumeCupPickUndo(notice.seq) },
                        )
                    }
                }
                // A pick that ended a recipe between its steps (#1226), with Undo.
                LaunchedEffect(ui.recipePickUndo) {
                    val notice = ui.recipePickUndo ?: return@LaunchedEffect
                    snackbarScope.launch {
                        snackbarHostState.showUndoMessage(
                            notice.message,
                            onUndo = { viewModel.undoRecipePick(notice.seq) },
                            onDrop = { viewModel.consumeRecipePickUndo(notice.seq) },
                        )
                    }
                }
                // A ↺ or Reset all from the "This cup" chip (#662), with Undo.
                LaunchedEffect(ui.cupResetUndo) {
                    val notice = ui.cupResetUndo ?: return@LaunchedEffect
                    snackbarScope.launch {
                        snackbarHostState.showCupUndoMessage(
                            notice.message,
                            onUndo = { viewModel.undoCupReset(notice.seq) },
                            onDrop = { viewModel.consumeCupResetUndo(notice.seq) },
                        )
                    }
                }
                // A built-in profile hidden from the library (#632): no confirm, one Undo.
                LaunchedEffect(ui.profileHideUndo) {
                    val notice = ui.profileHideUndo ?: return@LaunchedEffect
                    snackbarScope.launch {
                        snackbarHostState.showUndoMessage(
                            notice.message,
                            onUndo = { viewModel.undoHideProfile(notice.seq) },
                            onDrop = { viewModel.consumeHideUndo(notice.seq) },
                        )
                    }
                }
                // An unreadable store file was kept aside at load: say so once, with
                // a "Share" action for the kept-aside copies.
                LaunchedEffect(ui.keptAsideNotice) {
                    val msg = ui.keptAsideNotice ?: return@LaunchedEffect
                    snackbarScope.launch {
                        snackbarHostState.showKeptAsideMessage(
                            msg,
                            onShare = viewModel::shareKeptAside,
                            onDismiss = viewModel::consumeKeptAsideNotice,
                        )
                    }
                }
                // Display holds are visible-window only (#961). A timed "Keep
                // screen awake" runs from activity, not saver entry or telemetry.
                LaunchedEffect(viewModel) {
                    lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
                        val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
                        fun applyHold(keepOn: Boolean) {
                            if (((window.attributes.flags and flag) != 0) == keepOn) return
                            if (keepOn) window.addFlags(flag) else window.clearFlags(flag)
                        }
                        try {
                            combine(viewModel.ui, viewModel.firmware.ui) { s, firmware ->
                                s.screenHoldInput(firmware.running) to IdleHoldPrefs(s.screensaverAfterMin, s.keepScreenAwake, s.saverVisible)
                            }.distinctUntilChanged().collectLatest { (input, prefs) ->
                                followIdleScreenHold(viewModel.displayLastActivity, prefs, input, SystemClock::elapsedRealtime, ::applyHold)
                            }
                        } finally {
                            applyHold(false)
                        }
                    }
                }
                // The firmware-update flow, app-wide: leaving Settings never
                // hides a running flash or its power-cycle step (web parity,
                // audit L4 / M3).
                FirmwareUpdateHost(
                    viewModel.firmware,
                    ui.de1MachineInfo[coffee.crema.core.MmrRegister.FirmwareVersion],
                    FirmwareLinkControls(
                        state = ui.bleState,
                        onConnect = { withBlePermission(viewModel::connectFirmwareDe1) },
                        onDisconnect = viewModel::requestDisconnect,
                    ),
                )
                // A user Disconnect while the machine pours asks first (#320).
                if (ui.disconnectConfirm) {
                    val text = confirmText(ConfirmQuestion.DisconnectWhilePouring)
                    CremaConfirmDialog(
                        title = text.title,
                        body = text.body,
                        confirmLabel = text.confirmLabel,
                        action = ConfirmAction.DisconnectWhilePouring,
                        onConfirm = { viewModel.answerDisconnect(true) },
                        onDismiss = { viewModel.answerDisconnect(false) },
                    )
                }
                // Forget asks first (#618), in the core's words on both shells.
                ui.forgetConfirm?.takeIf { it != coffee.crema.core.ForgetKind.Scale || ui.scaleAssignmentIdle() }?.let { kind ->
                    val text = remember(kind) { forgetDeviceText(kind) }
                    CremaConfirmDialog(
                        title = text.title,
                        body = text.body,
                        confirmLabel = text.confirmLabel,
                        action = ConfirmAction.ForgetDevice,
                        onConfirm = { viewModel.answerForget(true) },
                        onDismiss = { viewModel.answerForget(false) },
                    )
                }
                // Re-usable debug-panel slot (Phase-0 readout) — hosted at the
                // `debug` route on both form factors.
                val debugSlot: @Composable () -> Unit = {
                    Surface(modifier = Modifier.fillMaxSize()) {
                        MainScreen(
                            viewModel = viewModel,
                            onConnect = { withBlePermission(viewModel::connect) },
                            onDisconnect = viewModel::requestDisconnect,
                            onConnectScale = { withBlePermission { viewModel.reconnectOrPairScale(coffee.crema.core.ScaleRole.Cup) } },
                            onDisconnectScale = viewModel::disconnectScale,
                            onTareScale = viewModel::tareScale,
                            onSetScaleVolume = viewModel::setScaleVolume,
                            onSetScaleStandbyMinutes = viewModel::setScaleStandbyMinutes,
                            onSetScaleFlowSmoothing = viewModel::setScaleFlowSmoothing,
                            onSetScaleAntiMistouch = viewModel::setScaleAntiMistouch,
                            onSetScaleMode = viewModel::setScaleMode,
                            onSetScaleAutoStop = viewModel::setScaleAutoStop,
                        )
                    }
                }
                // Tap any empty space to drop focus from an inline number field
                // (TapToEditValue commits on focus-loss) — a "tap away to confirm"
                // that doesn't require the keyboard's Done. Child clickables /
                // scrollables consume their own gestures, so only unhandled taps on
                // empty space reach here.
                val focusManager = LocalFocusManager.current
                Surface(
                    modifier = Modifier
                        .fillMaxSize()
                        // Screensaver + idle-sleep activity: observe EVERY touch
                        // on the Initial pass (before children), never consuming —
                        // the docs/41 C2 "bump on interaction" design. Cheap: one
                        // timestamp update per pointer event; the idle-sleep feed is
                        // throttled to one a second.
                        .pointerInput(Unit) {
                            awaitPointerEventScope {
                                while (true) {
                                    awaitPointerEvent(androidx.compose.ui.input.pointer.PointerEventPass.Initial)
                                    viewModel.noteUserInteraction()
                                }
                            }
                        }
                        .pointerInput(Unit) {
                            detectTapGestures(onTap = { focusManager.clearFocus() })
                        },
                    color = MaterialTheme.colorScheme.background,
                    contentColor = MaterialTheme.colorScheme.onBackground,
                ) {
                // A deep EnlargeableChart hands its chart up here so the fullscreen
                // expanded view lives in the main window — a Dialog's window is torn
                // down by the expand-to-landscape rotation, bouncing it closed.
                var fullscreenChart by remember { mutableStateOf<ExpandedChart?>(null) }
                // Where a temporary message sits: screens mark their bottom
                // bar / rail; CremaMessageHost reads them.
                val messageAnchors = remember { MessageAnchors() }
                CompositionLocalProvider(
                    LocalChartExpander provides { c -> fullscreenChart = c },
                    LocalMessageAnchors provides messageAnchors,
                    coffee.crema.ui.components.LocalScaleButtonPulse provides ui.scaleButtonPress?.seq,
                ) {
                Box(Modifier.fillMaxSize()) {
                // ONE adaptive APK. The tablet rail layout is multi-pane (rail +
                // list + detail, side-by-side cards) and only has room to breathe on
                // an expanded window; below that the fixed-width panes starve and
                // text wraps a character at a time (e.g. a 7"/8" tablet in portrait,
                // ~600–800dp). So anything narrower than Material's expanded
                // breakpoint (840dp) gets the phone shell — bottom nav + single
                // column + push details — which reflows cleanly at any width. A
                // tablet in landscape (≥840dp) still gets the full rail layout.
                // A chart expand forces landscape, which pushes screenWidthDp past the
                // 840dp breakpoint and would swap phone↔tablet nav hosts mid-flight —
                // and they hold independent back stacks, so you'd land on Brew instead
                // of the shot you opened. Hold the decision from the moment a chart
                // expands until the close-rotation has settled back to the pre-expand
                // width (not a timed delay — keyed off the width agreeing again), so
                // the nav host is never torn down and you return exactly where you were.
                val rawCompact = windowContentDpSize().width.value < 840
                var stableCompact by remember { mutableStateOf(rawCompact) }
                var chartHold by remember { mutableStateOf(false) }
                LaunchedEffect(fullscreenChart, rawCompact) {
                    if (fullscreenChart != null) chartHold = true
                    else if (rawCompact == stableCompact) chartHold = false
                    // else: mid-revert — width still landscape — keep holding.
                }
                if (!chartHold) stableCompact = rawCompact
                val isCompact = stableCompact
                // The two hosts keep independent NavControllers, so crossing the
                // breakpoint (e.g. a Pixel rotated to landscape, ~950dp) would
                // otherwise drop you on Brew. Hoist the current route — and the
                // Beans tab / filter / roaster shelf — above both, so the incoming
                // host reopens where the outgoing one was.
                var currentRoute by rememberSaveable { mutableStateOf("brew") }
                val onRouteChange: (String) -> Unit = {
                    currentRoute = it
                    viewModel.noteNavigation()
                }
                val beansState = rememberBeansViewState()
                // Every list's scroll position + search / sort / filter state
                // (issue #123), hoisted above both hosts like the route and
                // BeansViewState so a detail, an editor, a tab switch or a host
                // swap never drops your place.
                val listMemory = rememberListMemory()
                // An open Brew Log form (issue #10) is a pushed route on the
                // phone and a sheet on its owning tab on the tablet; the draft is
                // VM-held, so the incoming host just needs the right route.
                val logBrewOwner = viewModel.logBrew.collectAsStateWithLifecycle().value?.owner
                // The guided-brew recipe editor (issue #10 Phase 2): the same
                // hand-off — a pushed `recipe-edit` route on the phone, a side
                // sheet on the owning tab (Scale or Profiles) on the tablet.
                // The step editor (R11) rides the same route: one editor is open at a time.
                val recipeDocEdit = viewModel.recipeDocEdit.collectAsStateWithLifecycle().value
                val recipeEditOwner = viewModel.recipeEdit.collectAsStateWithLifecycle().value?.owner ?: recipeDocEdit?.owner
                // The brewing-method dialog (issue #10 feedback) rides on top of
                // either: a pushed `method-edit` route on the phone (over the
                // form that opened it), a side sheet on the tablet.
                val methodEdit = viewModel.methodEdit.collectAsStateWithLifecycle().value
                val restoreRoute = NavRestore.restoreRoute(
                    currentRoute,
                    logBrewOwner,
                    phone = isCompact,
                    recipeEditOwner = recipeEditOwner,
                    methodEditOwner = methodEdit?.ownerTab,
                ) ?: "brew"
                val routeOwners = NavRestore.owners(logBrewOwner, recipeEditOwner, methodEdit?.ownerTab, methodEdit?.parentRoute)
                Column(Modifier.fillMaxSize()) {
                RefusedStoresBanner(
                    stores = ui.refusedStores,
                    busy = ui.shotInProgress,
                    onTryAgain = viewModel::retryStore,
                    onSetAside = viewModel::putStoreAside,
                )
                val historyBanner = coffee.crema.ui.components.historyBannerText(
                    ui.historyHealth, ui.historyLost, ui.historyError, ui.historyUnsaved.size,
                ) != null
                // The storage notices (#310 P6a): under the history's own banner, never both at once.
                val storageBanner = !historyBanner &&
                    coffee.crema.ui.components.storageBannerText(ui.storageLevel, ui.storageNoticeDismissed) != null
                // The backup reminder (#619), under both: the core's backup_reminder_due,
                // its clock moving hourly while Crema stays open.
                var reminderNow by remember { mutableLongStateOf(System.currentTimeMillis()) }
                LaunchedEffect(Unit) {
                    while (true) {
                        kotlinx.coroutines.delay(60 * 60 * 1000L)
                        reminderNow = System.currentTimeMillis()
                    }
                }
                val reminderInput = ui.backupReminderInput(reminderNow)
                val reminderDue = remember(reminderInput) { backupReminderDue(reminderInput) }
                val reminderBanner = !historyBanner && !storageBanner && reminderDue
                var showFreeUp by remember { mutableStateOf(false) }
                val storageConfirm = coffee.crema.ui.screens.rememberSettingsConfirmState(viewModel)
                if (ui.refusedStores.isEmpty()) {
                    coffee.crema.ui.components.HistoryStoreBanner(
                        health = ui.historyHealth,
                        lost = ui.historyLost,
                        error = ui.historyError,
                        unsaved = ui.historyUnsaved.size,
                        busy = ui.shotInProgress,
                        onTryAgain = { viewModel.retryHistory() },
                        onSnapshot = { viewModel.resolveLostHistory(LibraryController.LostChoice.SNAPSHOT) },
                        onOldCopy = { viewModel.resolveLostHistory(LibraryController.LostChoice.OLD_COPY) },
                        onStartEmpty = { viewModel.resolveLostHistory(LibraryController.LostChoice.START_EMPTY) },
                        onShareUnsaved = {
                            // The newest unsaved shot, as the store holds it (#310 A3b).
                            ui.historyUnsaved.mapNotNull(viewModel::historyRow).maxByOrNull { it.completedAtMs }?.let { viewModel.shareShot(it.id) }
                        },
                        onFreeUp = { showFreeUp = true },
                    )
                    if (storageBanner) {
                        val (backUp, backingUp) = coffee.crema.ui.components.rememberBackUpAction(viewModel, ui, storageConfirm.launchSaveFile)
                        coffee.crema.ui.components.StorageBanner(
                            level = ui.storageLevel,
                            dismissed = ui.storageNoticeDismissed,
                            onBackUp = backUp,
                            onFreeUp = { showFreeUp = true },
                            onDismiss = viewModel::dismissStorageNotice,
                            backingUp = backingUp,
                        )
                    }
                    if (reminderBanner) {
                        val (backUp, backingUp) = coffee.crema.ui.components.rememberBackUpAction(viewModel, ui, storageConfirm.launchSaveFile)
                        coffee.crema.ui.components.BackupReminderBanner(
                            text = backupReminderText(reminderInput.lastBackupAtMs, reminderNow),
                            onBackUp = backUp,
                            onDismiss = viewModel::dismissBackupReminder,
                            backingUp = backingUp,
                        )
                    }
                }
                if (showFreeUp) {
                    coffee.crema.ui.components.FreeUpSpaceDialog(viewModel, ui, onDismiss = { showFreeUp = false })
                }
                // Free up space's backup waits for a place to save it (REVIEW-440 B1): the picker
                // opens once per request, a rotation included, and its answer goes back to the flow.
                val freeUpSaveLauncher = androidx.activity.compose.rememberLauncherForActivityResult(
                    ActivityResultContracts.CreateDocument("application/zip"),
                ) { uri -> viewModel.freeUpSaved(uri) }
                var freeUpSaveAsked by rememberSaveable { mutableStateOf<String?>(null) }
                LaunchedEffect(ui.freeUpSave) {
                    val name = ui.freeUpSave
                    if (name == null) freeUpSaveAsked = null
                    else if (freeUpSaveAsked != name) {
                        freeUpSaveAsked = name
                        freeUpSaveLauncher.launch(name)
                    }
                }
                // The restore report's "Back up first" file, the same way (#608).
                val restoreSaveLauncher = androidx.activity.compose.rememberLauncherForActivityResult(
                    ActivityResultContracts.CreateDocument("application/zip"),
                ) { uri -> viewModel.restoreSaved(uri) }
                var restoreSaveAsked by rememberSaveable { mutableStateOf<String?>(null) }
                LaunchedEffect(ui.restoreSave) {
                    val name = ui.restoreSave
                    if (name == null) restoreSaveAsked = null
                    else if (restoreSaveAsked != name) {
                        restoreSaveAsked = name
                        // No app to save with: say so, rather than wait for an answer that never comes (#680).
                        try {
                            restoreSaveLauncher.launch(name)
                        } catch (_: android.content.ActivityNotFoundException) {
                            viewModel.restoreSavePickerFailed()
                        }
                    }
                }
                Box(
                    Modifier
                        .weight(1f)
                        // The banner took the status-bar inset: don't pad under it twice.
                        .then(if (ui.refusedStores.isEmpty() && !historyBanner && !storageBanner && !reminderBanner) Modifier else Modifier.consumeWindowInsets(WindowInsets.statusBars)),
                ) {
                CompositionLocalProvider(
                    LocalListMemory provides listMemory,
                    LocalListShell provides if (isCompact) "phone" else "tablet",
                ) {
                if (isCompact) {
                    PhoneNavHost(
                        vm = viewModel,
                        onConnect = onRailConnect,
                        brewContent = { navTo ->
                            PhoneBrewScreen(viewModel, onNav = navTo, onConnect = onRailConnect)
                        },
                        scaleContent = { navTo ->
                            PhoneScaleScreen(viewModel, onNav = navTo, onConnect = onRailConnect)
                        },
                        profilesContent = { navTo, filter ->
                            PhoneProfilesScreen(viewModel, onNav = navTo, onConnect = onRailConnect, filter = filter)
                        },
                        beansContent = { navTo ->
                            PhoneBeansScreen(viewModel, onNav = navTo, onConnect = onRailConnect, beansState = beansState)
                        },
                        historyContent = { navTo ->
                            PhoneHistoryScreen(viewModel, onNav = navTo, onConnect = onRailConnect)
                        },
                        settingsContent = { navTo ->
                            PhoneSettingsScreen(
                                viewModel, onNav = navTo, onConnect = onRailConnect,
                                openSection = settingsSection, onSectionOpened = { settingsSection = null },
                            )
                        },
                        profileEditContent = { back ->
                            PhoneProfileEditScreen(viewModel, onBack = back)
                        },
                        beanEditContent = { back ->
                            PhoneBeanEditScreen(viewModel, onBack = back)
                        },
                        roasterEditContent = { back ->
                            PhoneRoasterEditScreen(viewModel, onBack = back)
                        },
                        logBrewContent = { back ->
                            coffee.crema.ui.brewlog.LogBrewScreen(viewModel, onBack = back)
                        },
                        recipeEditContent = { back ->
                            // Fixed for the entry's life: closing the step editor must not
                            // swap in the legacy one (and pop twice) as the route leaves.
                            val doc = remember { viewModel.recipeDocEdit.value != null }
                            if (doc) {
                                coffee.crema.ui.recipes.RecipeDocEditorScreen(viewModel, onBack = back)
                            } else {
                                coffee.crema.ui.brewlog.RecipeEditorScreen(viewModel, onBack = back)
                            }
                        },
                        methodEditContent = { back ->
                            coffee.crema.ui.brewlog.MethodEditScreen(viewModel, onBack = back)
                        },
                        methodEditSession = methodEdit?.session,
                        debugContent = debugSlot,
                        initialRoute = restoreRoute,
                        onRouteChange = onRouteChange,
                        routeOwners = routeOwners,
                        navRequest = ui.navRequest,
                        onNavRequestHandled = viewModel::consumeNavRequest,
                    )
                } else {
                // Tablet: tapping a rail connection pip opens the shared Devices
                // sheet (scale + DE1 status, connect/disconnect, auto-connect)
                // instead of connecting directly — its buttons run onRailConnect (#2).
                val devicesSheet = rememberDevicesSheetOpen(ui)
                var showDevices by devicesSheet
                // NavHost may retain its destination lambdas across the activity transition.
                val latestDevicesSheet by rememberUpdatedState(devicesSheet)
                val openDevices: (String) -> Unit = { latestDevicesSheet.value = true }
                // The remote status chip opens Settings ▸ Advanced, home of Multi-device.
                AppNavHost(
                    topBar = { navTo ->
                        ui.remoteStatus()?.let { status ->
                            RemoteStatusChip(status, onClick = { settingsSection = "advanced"; navTo("settings") })
                        }
                        BagEmptyDialog(ui, viewModel, onNav = navTo)
                    },
                    machineConnected = machineConnected,
                    scaleConnected = scaleConnected,
                    onRailConnect = openDevices,
                    brewContent = { navTo ->
                        BrewScreen(viewModel, onNav = navTo, onConnect = openDevices)
                    },
                    profilesContent = { navTo, filter ->
                        ProfilesScreen(viewModel, onNav = navTo, onConnect = openDevices, filter = filter)
                    },
                    beansContent = { navTo ->
                        BeansScreen(viewModel, onNav = navTo, onConnect = openDevices, beansState = beansState)
                    },
                    historyContent = { navTo ->
                        HistoryScreen(viewModel, onNav = navTo, onConnect = openDevices)
                    },
                    scaleContent = { navTo ->
                        ScaleScreen(viewModel, onNav = navTo, onConnect = openDevices, onScaleAction = onRailConnect)
                    },
                    settingsContent = { navTo ->
                        SettingsScreen(
                            viewModel, onNav = navTo, onConnect = openDevices,
                            openSection = settingsSection, onSectionOpened = { settingsSection = null },
                        )
                    },
                    beanEditContent = { back ->
                        BeanEditScreen(viewModel, onBack = back)
                    },
                    profileEditContent = { back ->
                        ProfileEditScreen(viewModel, onBack = back)
                    },
                    debugContent = debugSlot,
                    initialRoute = restoreRoute,
                    onRouteChange = onRouteChange,
                    routeOwners = routeOwners,
                    navRequest = ui.navRequest,
                    onNavRequestHandled = viewModel::consumeNavRequest,
                    // The brewing-method sheet opened from a tab (Brew setup,
                    // Profiles); the log form / recipe editor host their own.
                    extra = { coffee.crema.ui.brewlog.MethodEditSheet(viewModel) },
                )
                if (showDevices) {
                    TabletDevicesSheet(
                        ui = ui,
                        connected = machineConnected,
                        scaleConnected = scaleConnected,
                        onConnect = onRailConnect,
                        onForgetDe1 = viewModel::forgetDe1,
                        onForgetScale = viewModel::forgetScale,
                        onForgetDoseScale = viewModel::forgetDoseScale,
                        onMirrorFrom = { host, port -> viewModel.switchToSecondary(host, port); showDevices = false },
                        onStopMirroring = { viewModel.switchToNormal(); showDevices = false },
                        onConnectDirectly = { viewModel.connectDirectly(); showDevices = false },
                        onPairAgain = { viewModel.pairAgain(); showDevices = false },
                        onAllowLocalNetwork = viewModel::requestLocalNetwork,
                        onRetry = viewModel::retryReconnectNow,
                        onDismiss = { showDevices = false },
                        grinder = remember(viewModel) { viewModel.grinderDeviceHooks() },
                    )
                }
                }
                }
                }
                }
                // Temporary messages, just above the brew controls (the
                // anchors the screens mark), over everything but the dialogs.
                CremaMessageHost(snackbarHostState, wide = !isCompact)
                // What a scale-button press did: a pill from the top, over
                // every screen (the saver hides it; none is raised there).
                ScaleButtonPillHost(
                    pill = ui.scaleButtonPill?.takeIf { !ui.saverVisible },
                    onAction = viewModel::onScaleButtonPillAction,
                    onDismiss = viewModel::dismissScaleButtonPill,
                )
                val scalePicker by viewModel.scalePairing.state.collectAsStateWithLifecycle()
                val scalesSheetOpen by viewModel.scalesSheetOpen.collectAsStateWithLifecycle()
                scalePicker?.takeIf { ui.scaleAssignmentIdle() && !scalesSheetOpen }?.let { picker ->
                    coffee.crema.ui.components.ScalePairingDialog(
                        state = picker,
                        onChoose = { address -> viewModel.scalePairing.choose(picker.session, address) },
                        onRetry = { viewModel.rescanScales(picker.session) },
                        onCancel = { viewModel.cancelScalePairing(picker.session) },
                    )
                }
                // Hub: a remote asks to pair (relay v4) — type the code it shows.
                // Modal over any screen; dismiss = Cancel.
                ui.multiDevice.pendingPairing?.let { prompt ->
                    PairingCodeDialog(prompt = prompt, onPair = viewModel::submitPairingCode, onCancel = viewModel::cancelPairing)
                }
                // Remote: the pairing code sheet (relay v4).
                if (ui.multiDevice.relayPairing !is coffee.crema.ble.proxy.PairingState.Idle) {
                    RemotePairingSheet(
                        state = ui.multiDevice.relayPairing,
                        onCancel = viewModel::cancelRemotePairing,
                        onTryAgain = viewModel::retryRemotePairing,
                        onDismiss = viewModel::dismissPairing,
                    )
                }
                // Remote → standalone (T6): take the hub's settings, or keep mine.
                ui.adoptPrompt?.let { prompt ->
                    AdoptDialog(
                        prompt = prompt,
                        onUseHub = { viewModel.resolveAdoption(useHub = true) },
                        onKeepMine = { viewModel.resolveAdoption(useHub = false) },
                    )
                }
                // Debug builds: while a hardware-test fault is armed, say so
                // across the app (DESIGN.md §7). A shipped build draws nothing.
                Box(Modifier.align(Alignment.TopCenter).statusBarsPadding()) {
                    coffee.crema.faults.FaultInjectionBanner(viewModel.faults)
                }
                // Fullscreen expanded chart — drawn last, over everything.
                fullscreenChart?.let { fc ->
                    ChartExpandOverlay(chart = fc, onClose = { fullscreenChart = null })
                }
                // Screensaver — above even the chart overlay; a tap clears it
                // and wakes the machine only from the app's own idle sleep
                // (PresenceController.dismissSaver); a swipe, Back, Home or
                // Recents never does.
                if (ui.saverVisible) {
                    SaverOverlay(
                        controller = viewModel.saver,
                        ui = ui,
                        tankDepth = viewModel.saverTankDepth,
                        lastActivity = viewModel.displayLastActivity,
                        window = window,
                        onWake = viewModel::dismissSaver,
                        // Back on the saver leaves the app, as at its root.
                        onLeave = { moveTaskToBack(true) },
                    )
                }
                }
                }
                }
            }
        }
    }

    /** singleTask re-entry — the Visualizer / Google Drive OAuth redirects land here. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (!gatePassed) {
            pendingCallback = intent
            return
        }
        handleVisualizerCallback(intent)
        handleDriveCallback(intent)
        handleNoticeOpen(intent)
    }

    /** A Shot done or Descale due tap (#825): the shot in History, or a Settings section. */
    private fun handleNoticeOpen(intent: Intent?) {
        intent ?: return
        when (val destination = coffee.crema.MachineNotices.takeDestination(intent)) {
            is coffee.crema.MachineNotices.Destination.History -> {
                viewModel.openShotInHistory(destination.shotId)
                viewModel.requestNav("history")
            }
            coffee.crema.MachineNotices.Destination.Maintenance -> {
                settingsSection = coffee.crema.MachineNotices.MAINTENANCE_SECTION
                viewModel.requestNav("settings")
            }
            is coffee.crema.MachineNotices.Destination.Page -> viewModel.requestNav(destination.route)
            null -> Unit
        }
    }

    /** Route a `crema://visualizer/callback?code&state` redirect to the controller. */
    private fun handleVisualizerCallback(intent: Intent?) {
        val uri = intent?.data ?: return
        if (uri.scheme == "crema" && uri.host == "visualizer") {
            viewModel.visualizer.handleCallback(
                code = uri.getQueryParameter("code"),
                returnedState = uri.getQueryParameter("state"),
                error = uri.getQueryParameter("error"),
            )
        }
    }

    /** Route a `com.googleusercontent.apps.<id>:/oauth2redirect?code&state` Google
     *  Drive redirect (the reversed-client-id custom scheme) to the controller. */
    private fun handleDriveCallback(intent: Intent?) {
        val uri = intent?.data ?: return
        if (uri.scheme?.startsWith("com.googleusercontent.apps") == true) {
            viewModel.drive.handleCallback(
                code = uri.getQueryParameter("code"),
                returnedState = uri.getQueryParameter("state"),
                error = uri.getQueryParameter("error"),
            )
        }
    }

    /** Request BLE permissions if needed, then run [action] (scan + connect). */
    private fun withBlePermission(action: () -> Unit) {
        val missing = blePermissions.any {
            ContextCompat.checkSelfPermission(this, it) != PackageManager.PERMISSION_GRANTED
        }
        if (missing) {
            pendingPermissionAction = action
            permissionLauncher.launch(blePermissions)
        } else {
            action()
        }
    }

    /** Open this app's system settings page (its runtime permissions live there) —
     *  used when a BLE permission is permanently denied and can no longer be
     *  requested in-app, so a Connect tap always leads somewhere. */
    private fun openAppSettings() {
        runCatching {
            startActivity(
                Intent(
                    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.fromParts("package", packageName, null),
                ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        }
    }
}

@Composable
private fun MainScreen(
    viewModel: MainViewModel,
    onConnect: () -> Unit,
    onDisconnect: () -> Unit,
    onConnectScale: () -> Unit,
    onDisconnectScale: () -> Unit,
    onTareScale: () -> Unit,
    onSetScaleVolume: (Int) -> Unit,
    onSetScaleStandbyMinutes: (Int) -> Unit,
    onSetScaleFlowSmoothing: (Boolean) -> Unit,
    onSetScaleAntiMistouch: (Boolean) -> Unit,
    onSetScaleMode: (Int) -> Unit,
    onSetScaleAutoStop: (Int) -> Unit,
) {
    val ui by viewModel.ui.collectAsStateWithLifecycle()

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("Crema", style = MaterialTheme.typography.headlineSmall)
        Text(
            "Phase-0 FFI/BLE path: cargo-ndk → UniFFI → Compose → live DE1 BLE.",
            style = MaterialTheme.typography.bodySmall,
        )

        val connected = ui.bleState == De1BleManager.State.READY ||
            ui.bleState == De1BleManager.State.CONNECTING ||
            ui.bleState == De1BleManager.State.DISCOVERING ||
            ui.bleState == De1BleManager.State.SUBSCRIBING ||
            ui.bleState == De1BleManager.State.SCANNING

        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(
                onClick = onConnect,
                enabled = !connected,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Connect to DE1") }

            OutlinedButton(
                onClick = onDisconnect,
                enabled = connected,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Disconnect") }
        }

        // Machine control (AND5) — proves requestMachineState round-trips to a
        // real DE1. The Brew screen replaces these with the real controls in M1/M2.
        val de1Ready = ui.bleState == De1BleManager.State.READY
        Text("Machine control", style = MaterialTheme.typography.titleMedium)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = viewModel::wake, enabled = de1Ready) { Text("Wake") }
            Button(onClick = viewModel::sleep, enabled = de1Ready) { Text("Sleep") }
            Button(onClick = viewModel::startEspresso, enabled = de1Ready) { Text("Espresso") }
            OutlinedButton(onClick = viewModel::stopShot, enabled = de1Ready) { Text("Stop") }
        }

        // Debug builds: the hardware test list's fault hooks (DESIGN.md §7).
        // A shipped build draws nothing here.
        coffee.crema.faults.FaultInjectionPanel(viewModel.faults)

        LiveReadouts(viewModel.live) { live ->
            ScaleSection(
                scaleState = ui.scaleState,
                scaleName = ui.scaleName,
                scaleFirmware = ui.scaleFirmware,
                scaleSerial = ui.scaleSerial,
                scaleWeightG = live.scaleWeightG,
                scaleFlowGPerS = live.scaleFlowGPerS,
                scaleTimerMs = live.scaleTimerMs,
                scaleBatteryPercent = ui.scaleBatteryPercent,
                volumeRange = ui.scaleCapabilities?.volume,
                scaleVolume = ui.scaleVolume,
                standbyRange = ui.scaleCapabilities?.standby,
                scaleStandbyMinutes = ui.scaleStandbyMinutes,
                flowSmoothingSupported = ui.scaleCapabilities?.flow_smoothing == true,
                scaleFlowSmoothing = ui.scaleFlowSmoothing,
                antiMistouchSupported = ui.scaleCapabilities?.anti_mistouch == true,
                scaleAntiMistouch = ui.scaleAntiMistouch,
                modes = ui.scaleCapabilities?.modes ?: emptyList(),
                scaleActiveMode = ui.scaleActiveMode,
                autoStopSupported = ui.scaleCapabilities?.auto_stop == true,
                scaleAutoStop = ui.scaleAutoStop,
                onConnectScale = onConnectScale,
                onDisconnectScale = onDisconnectScale,
                onTareScale = onTareScale,
                onSetScaleVolume = onSetScaleVolume,
                onSetScaleStandbyMinutes = onSetScaleStandbyMinutes,
                onSetScaleFlowSmoothing = onSetScaleFlowSmoothing,
                onSetScaleAntiMistouch = onSetScaleAntiMistouch,
                onSetScaleMode = onSetScaleMode,
                onSetScaleAutoStop = onSetScaleAutoStop,
            )
        }

        LiveReadouts(viewModel.live) { live ->
            ReadoutCard(
                bleState = ui.bleState.name,
                status = ui.status,
                machineState = ui.machineState,
                shotPhase = ui.shotPhase,
                telemetry = live.debugLine(),
            )
        }

        Text("Decoded events", style = MaterialTheme.typography.titleMedium)
        LiveReadouts(viewModel.live) { live ->
            LazyColumn(
                modifier = Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                items(live.eventLog) { line ->
                    Text(
                        line,
                        style = MaterialTheme.typography.bodySmall,
                        fontFamily = FontFamily.Monospace,
                    )
                }
            }
        }
    }
}

/**
 * The scale section: a Connect button, a live weight readout, a Tare button,
 * and any capability-gated configuration controls. The scale connection is
 * independent of the DE1 — it works with or without a machine connected.
 *
 * `scaleFlowGPerS` / `scaleTimerMs` / `scaleBatteryPercent` are the scale's own
 * native readings — only populated for scales that report them (the Bookoo);
 * shown as raw data alongside the weight.
 *
 * Configuration controls are **capability-gated, never device-gated**: each
 * control renders only when its capability is present in the core's
 * `ScaleCapabilities` — the volume / standby steppers when their range is
 * non-null and over exactly that scale-reported `[min, max]` range, the flow-
 * smoothing / anti-mistouch toggles when their flag is set, the mode buttons
 * when the scale lists any modes, the auto-stop selector when `auto_stop` is
 * set. The UI never branches on the concrete scale model — a weight-only
 * scale simply shows no configuration controls.
 *
 * Every configuration control is **two-way**: `scaleVolume` /
 * `scaleStandbyMinutes` / `scaleFlowSmoothing` / `scaleAutoStop` follow the
 * scale's live values decoded from every Bookoo weight notification, while
 * `scaleAntiMistouch` and `scaleActiveMode` follow the scale's `ff12` command
 * channel (the `03 0c` / `03 0e` responses surfaced as `Event.ScaleConfig`).
 * So the controls reflect the real device state — the mode and auto-stop
 * selectors highlight the live current mode.
 */
@Composable
private fun ScaleSection(
    scaleState: ScaleBleManager.State,
    /**
     * The connected scale's BLE advertised name, or null when no scale is
     * connected — shown as the scale card's header so the card is titled with
     * the actual device.
     */
    scaleName: String?,
    /**
     * The connected scale's firmware version, pre-formatted `"M.m.p"`, or null
     * until the scale's serial response arrives — shown as a raw readout.
     */
    scaleFirmware: String?,
    /**
     * The connected scale's serial number, or null until the scale's serial
     * response arrives — shown as a raw readout.
     */
    scaleSerial: String?,
    scaleWeightG: Float?,
    scaleFlowGPerS: Float?,
    scaleTimerMs: Long?,
    /**
     * The scale's battery charge percentage, or null when it does not report
     * one — shown as a raw readout in the scale card.
     */
    scaleBatteryPercent: Int?,
    /**
     * The connected scale's settable beeper-volume bounds, or null when the
     * scale's volume is not settable — the volume control is gated on this.
     */
    volumeRange: RangeCapability?,
    /** The volume step the control shows; tracks the scale's live value. */
    scaleVolume: Int,
    /**
     * The connected scale's auto-standby-timeout bounds (minutes), or null
     * when the scale has no configurable auto-standby — the standby control is
     * gated on this.
     */
    standbyRange: RangeCapability?,
    /** The standby timeout (minutes) the control shows; tracks the live value. */
    scaleStandbyMinutes: Int,
    /** Whether the scale supports flow smoothing — gates the toggle. */
    flowSmoothingSupported: Boolean,
    /** The flow-smoothing toggle state currently shown; tracks the live value. */
    scaleFlowSmoothing: Boolean,
    /** Whether the scale supports anti-mistouch — gates the toggle. */
    antiMistouchSupported: Boolean,
    /** The anti-mistouch toggle state currently shown; tracks the live value. */
    scaleAntiMistouch: Boolean,
    /**
     * The scale's selectable display modes — empty when the scale has no
     * switchable modes; the mode buttons are gated on this being non-empty.
     */
    modes: List<ModeInfo>,
    /**
     * The active display-mode id currently selected on the scale, or null
     * until the first `ff12` settings response arrives; tracks the scale's
     * live value so the mode selector highlights the real current mode.
     */
    scaleActiveMode: Int?,
    /** Whether the scale supports an auto-stop-mode setting — gates the selector. */
    autoStopSupported: Boolean,
    /**
     * The auto-stop mode id currently selected on the scale (`0` = Flow-Stop,
     * `1` = Cup-Removal), or null until the first reading arrives; tracks the
     * scale's live value so the selector highlights the real current mode.
     */
    scaleAutoStop: Int?,
    onConnectScale: () -> Unit,
    onDisconnectScale: () -> Unit,
    onTareScale: () -> Unit,
    onSetScaleVolume: (Int) -> Unit,
    onSetScaleStandbyMinutes: (Int) -> Unit,
    onSetScaleFlowSmoothing: (Boolean) -> Unit,
    onSetScaleAntiMistouch: (Boolean) -> Unit,
    onSetScaleMode: (Int) -> Unit,
    onSetScaleAutoStop: (Int) -> Unit,
) {
    val scaleConnected = scaleState == ScaleBleManager.State.READY ||
        scaleState == ScaleBleManager.State.CONNECTING ||
        scaleState == ScaleBleManager.State.DISCOVERING ||
        scaleState == ScaleBleManager.State.SUBSCRIBING ||
        scaleState == ScaleBleManager.State.SCANNING
    val scaleReady = scaleState == ScaleBleManager.State.READY

    Card(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            // The card is titled with the connected scale's advertised name
            // once known, falling back to a plain "Scale" before connect.
            Text(scaleName ?: "Scale", style = MaterialTheme.typography.titleMedium)
            Field("Weight", scaleWeightG?.let { fmt("%.1f g", it) } ?: "—")
            Field("Flow", scaleFlowGPerS?.let { fmt("%.1f g/s", it) } ?: "—")
            Field("Timer", scaleTimerMs?.let { fmt("%.1f s", it / 1000.0) } ?: "—")
            Field("Battery", scaleBatteryPercent?.let { "$it %" } ?: "—")
            // The scale's identity from its connect-time serial response.
            Field("Firmware", scaleFirmware ?: "—")
            Field("Serial", scaleSerial ?: "—")

            Button(
                onClick = onConnectScale,
                enabled = !scaleConnected,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Connect scale") }

            OutlinedButton(
                onClick = onDisconnectScale,
                enabled = scaleConnected,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Disconnect scale") }

            OutlinedButton(
                onClick = onTareScale,
                enabled = scaleReady,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Tare") }

            // Capability-gated: a volume-capable scale (the Bookoo) shows the
            // beep-volume stepper over its own reported range; a weight-only
            // scale has no `volume` capability and shows nothing here.
            if (volumeRange != null) {
                ConfigStepper(
                    label = "Beep volume",
                    value = scaleVolume,
                    range = volumeRange.min.toInt()..volumeRange.max.toInt(),
                    enabled = scaleReady,
                    onSetValue = onSetScaleVolume,
                )
            }

            // Capability-gated: shown only for a scale that exposes a
            // configurable auto-standby timeout, over its reported range.
            if (standbyRange != null) {
                ConfigStepper(
                    label = "Standby (min)",
                    value = scaleStandbyMinutes,
                    range = standbyRange.min.toInt()..standbyRange.max.toInt(),
                    enabled = scaleReady,
                    onSetValue = onSetScaleStandbyMinutes,
                )
            }

            // Capability-gated: shown only for a scale that supports the
            // flow-smoothing toggle.
            if (flowSmoothingSupported) {
                ConfigToggle(
                    label = "Flow smoothing",
                    checked = scaleFlowSmoothing,
                    enabled = scaleReady,
                    onCheckedChange = onSetScaleFlowSmoothing,
                )
            }

            // Capability-gated: shown only for a scale that supports the
            // anti-mistouch toggle.
            if (antiMistouchSupported) {
                ConfigToggle(
                    label = "Anti-mistouch",
                    checked = scaleAntiMistouch,
                    enabled = scaleReady,
                    onCheckedChange = onSetScaleAntiMistouch,
                )
            }

            // Capability-gated: a row of mode buttons, one per scale-reported
            // mode; shown only when the scale lists any switchable modes.
            if (modes.isNotEmpty()) {
                ModeSelector(
                    modes = modes,
                    selectedMode = scaleActiveMode,
                    enabled = scaleReady,
                    onSetMode = onSetScaleMode,
                )
            }

            // Capability-gated: a two-option auto-stop-mode selector; shown
            // only for a scale that supports the auto-stop-mode setting.
            if (autoStopSupported) {
                AutoStopSelector(
                    enabled = scaleReady,
                    selectedMode = scaleAutoStop,
                    onSetMode = onSetScaleAutoStop,
                )
            }
        }
    }
}

/**
 * A `−` / `+` stepper for a whole-number scale setting (beep volume,
 * auto-standby timeout) over the scale-reported [range] (`min..max`).
 * Write-only for this slice: the scale's true current value is not read back
 * (that needs the `0x0f` settings decode), so [value] reflects only what the
 * user last set and starts at a sensible default.
 *
 * Each tap calls [onSetValue] with the new step, which the view model forwards
 * to the matching core setter; the `−` / `+` buttons disable at the range ends
 * so [onSetValue] is only ever called with an in-[range] value.
 */
@Composable
private fun ConfigStepper(
    label: String,
    value: Int,
    range: IntRange,
    enabled: Boolean,
    onSetValue: (Int) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(label, style = MaterialTheme.typography.labelSmall)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OutlinedButton(
                onClick = { onSetValue(value - 1) },
                enabled = enabled && value > range.first,
            ) { Text("−") }
            Text(
                "$value",
                style = MaterialTheme.typography.titleMedium,
                fontFamily = FontFamily.Monospace,
                modifier = Modifier.weight(1f),
                textAlign = TextAlign.Center,
            )
            OutlinedButton(
                onClick = { onSetValue(value + 1) },
                enabled = enabled && value < range.last,
            ) { Text("+") }
        }
    }
}

/**
 * A labelled on/off toggle for a boolean scale setting (flow smoothing,
 * anti-mistouch). Two-way: [checked] tracks the scale's live value (flow
 * smoothing from the weight stream, anti-mistouch from the `ff12` command
 * channel) and is updated optimistically on a user change. Each change calls
 * [onCheckedChange], which the view model forwards to the matching core setter.
 */
@Composable
private fun ConfigToggle(
    label: String,
    checked: Boolean,
    enabled: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            modifier = Modifier.weight(1f),
        )
        Switch(
            checked = checked,
            onCheckedChange = onCheckedChange,
            enabled = enabled,
        )
    }
}

/**
 * A row of buttons, one per scale-reported display [modes] entry, each
 * labelled with the mode's name. Tapping a button calls [onSetMode] with the
 * mode's `id`, which the view model forwards to the core's `setScaleMode` —
 * which yields three ordered `WriteScale` commands.
 *
 * Two-way: the scale reports its active display mode on its `ff12` command
 * channel (the `03 0e` settings response), so [selectedMode] tracks that real
 * value and the matching button is highlighted (filled) while the others stay
 * outlined. A tap still issues the write; the live `ScaleConfig` stream then
 * confirms it.
 */
@Composable
private fun ModeSelector(
    modes: List<ModeInfo>,
    selectedMode: Int?,
    enabled: Boolean,
    onSetMode: (Int) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("Mode", style = MaterialTheme.typography.labelSmall)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            modes.forEach { mode ->
                val id = mode.id.toInt()
                // The mode the scale reports as active is highlighted with a
                // filled button; the others stay outlined.
                if (id == selectedMode) {
                    Button(
                        onClick = { onSetMode(id) },
                        enabled = enabled,
                        modifier = Modifier.weight(1f),
                    ) { Text(mode.name) }
                } else {
                    OutlinedButton(
                        onClick = { onSetMode(id) },
                        enabled = enabled,
                        modifier = Modifier.weight(1f),
                    ) { Text(mode.name) }
                }
            }
        }
    }
}

/**
 * A two-option selector for the scale's auto-stop mode — Flow-Stop (`id = 0`)
 * or Cup-Removal (`id = 1`). Tapping a button calls [onSetMode] with that id,
 * which the view model forwards to the core's `setScaleAutoStop`.
 *
 * Two-way: the scale echoes its live auto-stop mode in every weight
 * notification, so [selectedMode] tracks that real value and the matching
 * button is highlighted (filled) while the others stay outlined. A tap still
 * issues the write; the live stream then confirms it.
 */
@Composable
private fun AutoStopSelector(
    enabled: Boolean,
    selectedMode: Int?,
    onSetMode: (Int) -> Unit,
) {
    // id -> label; the order matches the AutoStopMode discriminants.
    val options = listOf(0 to "Flow-Stop", 1 to "Cup-Removal")
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("Auto-stop", style = MaterialTheme.typography.labelSmall)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            options.forEach { (id, label) ->
                // The mode the scale reports as current is highlighted with a
                // filled button; the others stay outlined.
                if (id == selectedMode) {
                    Button(
                        onClick = { onSetMode(id) },
                        enabled = enabled,
                        modifier = Modifier.weight(1f),
                    ) { Text(label) }
                } else {
                    OutlinedButton(
                        onClick = { onSetMode(id) },
                        enabled = enabled,
                        modifier = Modifier.weight(1f),
                    ) { Text(label) }
                }
            }
        }
    }
}

@Composable
private fun ReadoutCard(
    bleState: String,
    status: String,
    machineState: String?,
    shotPhase: String?,
    telemetry: String?,
) {
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Field("BLE", bleState)
            Field("Status", status)
            Spacer(Modifier.height(4.dp))
            Field("Machine state", machineState ?: "—")
            Field("Shot phase", shotPhase ?: "—")
            Field("Telemetry", telemetry ?: "—")
        }
    }
}

@Composable
private fun Field(label: String, value: String) {
    Column {
        Text(label, style = MaterialTheme.typography.labelSmall)
        Text(
            value,
            style = MaterialTheme.typography.bodyMedium,
            fontFamily = FontFamily.Monospace,
        )
    }
}

/**
 * A remote is leaving its hub (T6, spec §7.5): use the hub's machine and
 * brew settings on this device from now on, or keep this device's own.
 * Dismissing keeps mine; "Use <hub>'s" is the highlighted choice.
 */
@Composable
private fun AdoptDialog(prompt: AdoptPrompt, onUseHub: () -> Unit, onKeepMine: () -> Unit) {
    AlertDialog(
        onDismissRequest = onKeepMine,
        title = { Text("Use ${prompt.hubName}’s machine and brew settings on this device?") },
        text = {
            Column {
                Text(
                    if (prompt.changed == 1) "1 setting on this device differs from ${prompt.hubName}’s."
                    else "${prompt.changed} settings on this device differ from ${prompt.hubName}’s.",
                )
            }
        },
        confirmButton = { Button(onClick = onUseHub) { Text("Use ${prompt.hubName}’s") } },
        dismissButton = { TextButton(onClick = onKeepMine) { Text("Keep mine") } },
    )
}
