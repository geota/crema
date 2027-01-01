package coffee.crema.ui

import coffee.crema.core.DescaleBoiler
import coffee.crema.core.EventMaintenanceProgressInner
import coffee.crema.core.ScaleCapabilities
import coffee.crema.core.Bean
import coffee.crema.core.MaintenanceState
import coffee.crema.drive.DriveSync
import coffee.crema.core.MaintenanceReadout
import coffee.crema.beans.LibraryStore
import coffee.crema.maintenance.MaintenanceStore
import coffee.crema.maintenance.defaultMaintenanceState
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.MirroredSettings
import coffee.crema.visualizer.VisualizerSync
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.StopReason
import coffee.crema.profiles.CremaProfile
import coffee.crema.core.MachineState
import coffee.crema.decent.DecentSync

/** The default preferences ([AppPrefs], built from the core's default
 *  bundle): the settings fields of [MainUiState] and its groups start from these. */
internal val DefaultPrefs = AppPrefs()

/** A snapshot of what the screens show, except the high-rate readouts:
 *  those are [LiveTelemetry], in a flow of their own, so a telemetry sample
 *  does not re-emit this state to every screen. */
data class MainUiState(
    val bleState: De1BleManager.State = De1BleManager.State.IDLE,
    /** Whether the phone's Bluetooth adapter is on. Drives the Devices sheet's
     *  "Bluetooth is off" banner + greyed Pair buttons; a transition to ON
     *  re-triggers auto-connect for remembered devices. */
    val bluetoothOn: Boolean = true,
    /** Most recent status line (scan / connect / error transitions). */
    val status: String = "Idle",
    /** Latest decoded machine state + substate, or null before the first one. */
    val machineState: String? = null,
    /** Latest shot phase. */
    val shotPhase: String? = null,
    /** Zero-based active frame index (`Event.ShotFrameChanged`); resets each shot. */
    val shotFrame: Int = 0,
    /** The running or last shot's steps up to its last step change, in the
     *  core's words: what ended each finished one. Read on each frame change. */
    val shotSteps: List<coffee.crema.core.ShotStep> = emptyList(),
    /** True between `ShotStarted` and `ShotCompleted` — drives resting↔extracting UI. */
    val shotInProgress: Boolean = false,
    /** A de1app settings.tdb import waiting on the user's yes (#656). */
    val de1appImport: coffee.crema.settings.De1appImportReview.Changes? = null,
    /** Raw machine-state name (e.g. `"Espresso"`) for `==` comparisons, or null. */
    val machineStateName: MachineState? = null,
    /** Raw machine-substate name (e.g. `"Pouring"`), or null. */
    val machineSubstate: String? = null,
    /** Human-readable message for the machine fault core says to surface
     *  (`Event.MachineErrorChanged`), else null — the same copy as web. */
    val machineError: String? = null,
    /** Why this device's last shot start was refused, while the Brew status
     *  card shows it ("Can't start shot"); null once dismissed, a profile is
     *  picked, or the next start or shot begins. A remote's refusals stay
     *  messages. */
    val shotStartError: String? = null,
    /** The refused start was "Require scale to start" with no scale to
     *  reconnect (#637): the status card offers Connect. */
    val shotStartConnect: Boolean = false,
    /** Maintenance categories ("filter", "descale", "clean") whose Brew card
     *  was dismissed this session; a relaunch shows them again. */
    val maintenanceDismissed: Set<String> = emptySet(),
    /** The maintenance cycle (Descale / Clean / AirPurge) core is following
     *  (`Event.MaintenanceProgress`) — held for preheat on old firmware,
     *  requested, or running with the descale countdown; null when none is
     *  (including once it finishes or is cancelled). Web: `snapshot.maintenance`. */
    val maintenanceRun: EventMaintenanceProgressInner? = null,
    /** Whether the steam boiler is cool enough to descale (`Event.DescaleBoilerChanged`), for the descale confirm. */
    val descaleBoiler: DescaleBoiler = DescaleBoiler.Unknown,
    /** The core's resolved hot-water target (`Event.HotWaterTarget`, or a
     *  re-read after this device's own input changes): the chips and mode
     *  card show its amount. Null until the core has a dose. */
    val hotWaterTarget: coffee.crema.core.HotWaterTarget? = null,
    /** The time to ready while the DE1 heats after a wake (#671,
     *  `Event.TimeToReady`; on a remote, the hub's from its snapshot). Null
     *  before the first one: the surfaces show plain "Heating". */
    val timeToReady: coffee.crema.core.TimeToReadyView? = null,
    /** When [timeToReady] came, on this device's wall clock: its seconds count
     *  from here ([timeToReadyAtWallMs], [rememberTtrTick]). */
    val timeToReadyFromWallMs: Long? = null,
    /** A remote asked "Tell me when ready" (#671): one notification on the
     *  firmware's Ready, then cleared. */
    val readyNotifyRequested: Boolean = false,
    /** Monotonic ms when the DE1 entered the current service mode (Steam /
     *  HotWater / HotWaterRinse), or null when no service mode is running. */
    val modeStartedAtMs: Long? = null,
    /** Monotonic ms when the DE1 last left a run (a shot, steam, hot water or
     *  a flush), or null when none has ended since the app started. Brew's
     *  Steam, Hot water and Flush start nothing for a second after (X60). */
    val runEndedAtMs: Long? = null,
    // ── Auto-connect (per device = a remembered address) ──────────────────────
    /** The remembered milk thermometer (#853; the same rule), its advertised
     *  name, and its link, for Devices and the rail. */
    val rememberedThermometerAddress: String? = null,
    val rememberedThermometerName: String? = null,
    val thermometer: ThermometerUi = ThermometerUi(),
    /** The webhook settings (persisted, shared, #661). One field: this class
     *  is at the JVM's limit on constructor arguments. */
    val webhooks: WebhookSettingsUi = WebhookSettingsUi(),
    /** A route the app asked the nav host to open (the pill's "Set up" →
     *  `scale`); the host navigates and clears it. */
    val navRequest: String? = null,
    /** The user's AC-frequency OVERRIDE (0 = auto-detect, 50, 60) — kept apart
     *  from the resolved [lineFreqHz] so the toggle reads "Auto" even after the
     *  detector locks a value. */
    val lineFreqOverride: Float = 0f,
    /** Summary of the last completed shot (Last-shot card), or null. */
    val lastShot: LastShot? = null,
    /** Which auto-stop condition ended the last shot (weight / volume /
     *  max-time), or null when the user stopped it (or no shot yet).
     *  Cleared on the next ShotStarted — the stop-conditions card
     *  highlights the row that fired instead of toasting. */
    val lastStopReason: StopReason? = null,
    /** What will actually end the shot, straight from the core — live armed
     *  targets during a shot, the prospective picture between them. The ONLY
     *  source for stop-condition UI: re-deriving it from the active profile is
     *  what let the Brew card promise a target the core had never armed
     *  (geota/crema#56). Null before the core has reported once. */
    val stopTargets: StopTargetsView? = null,
    /** Non-null while an aborted-shot discard can be undone — the message
     *  MainActivity shows in an action snackbar ("Undo"). */
    val discardToastMessage: String? = null,
    /** Non-null while a Quick Controls Save that updated a profile in place
     *  can be undone — MainActivity shows it in an action snackbar ("Undo"). */
    val quickSaveUndo: UndoNotice? = null,
    /** Non-null while a bag selection's one change (profile, grinder, grind;
     *  review F6) can be undone — MainActivity shows it with "Undo". */
    val bagSelectUndo: UndoNotice? = null,
    /** A profile pick that cleared this cup's changes (#662): its message, with Undo. */
    val cupPickUndo: UndoNotice? = null,
    /** A pick that ended a recipe armed or between steps (#1226), with Undo of the selection. */
    val recipePickUndo: UndoNotice? = null,
    /** A ↺ or Reset all from the "This cup" chip (#662), with Undo. */
    val cupResetUndo: UndoNotice? = null,
    /** Non-null while hiding a built-in profile can be undone (#632):
     *  MainActivity shows it with "Undo". */
    val profileHideUndo: UndoNotice? = null,
    /** Non-null while a saved profile that wasn't loaded can be loaded from
 *  its message (#646, #611): MainActivity offers "Load now". */
    val loadNowOffer: LoadNowOffer? = null,
    /** Non-null when an Add grinder named one already owned (#488 follow-up
     *  18): MainActivity offers "Add another" (a second record of the model). */
    val addAnotherOffer: AddAnotherOffer? = null,
    /**
     * Built-in profiles from the core (`builtinCremaProfiles()`), loaded once at
     * startup. The Brew header picker chooses from these until the profile
     * library (M3) adds user profiles.
     */
    val profiles: List<CremaProfile> = emptyList(),
    /** Hidden (archived) built-in profile ids — filtered out of the active grid
     *  except under the Profiles "Hidden" facet. */
    val hiddenProfileIds: Set<String> = emptySet(),
    /** When each profile was last loaded on Brew (Unix ms): the library's Recent sort (#623). */
    val profileLastUsed: Map<String, Long> = emptyMap(),
    /** The selected profile's id (the Brew header's active profile), or null. */
    val activeProfileId: String? = null,
    /** This device's own profile selection was cleared by the user (the
     *  active one deleted or hidden, a bag pick with none): kept across a
     *  restart, so the launch doesn't seed the first profile as it does on a
     *  fresh install (PLAN follow-up 5). Any pick sets it back. */
    val profileCleared: Boolean = false,
    /** A paired remote's view of the hub's cup changes, from its snapshot's
     *  `cup` (#663), with its unanswered edits laid over them. Always null on
     *  the device holding the machine: its cup is the core's ([resolvedCup]). */
    val brewParams: coffee.crema.core.CupChanges? = null,
    /** The dose follow Brew's dose card shows (#667): this device's core's on
     *  the device holding the machine; the hub's, from its snapshot, on a
     *  remote (which never runs dose follow itself). Null = none yet. */
    val doseFollow: coffee.crema.core.DoseFollowView? = null,
    /** The milk probe (#853, alpha): this device's core's on the device
     *  holding the machine; the hub's on a remote. Null = none seen yet. */
    val milkProbe: coffee.crema.core.MilkProbeView? = null,
    /** Whether that probe may stop steam on this device (#857); on a remote the hub's view says. */
    val milkStop: MilkStopUi = MilkStopUi(),
    /** The next cup as the core resolves it (#659, #662): dose, yield, brew
     *  temperature and pre-infusion, each with its source. What Brew, Quick
     *  Controls and the Scale target show; null until the first read. */
    val resolvedCup: coffee.crema.core.ResolvedCup? = null,
    /**
     * True while a profile is being uploaded to the DE1 (between
     * `ProfileUploadStarted` and `ProfileUploadCompleted`/`Failed`) — drives the
     * header "Uploading…" hint and the Coffee button's syncing state during the
     * gated shot start.
     */
    val profileUploading: Boolean = false,
    /**
     * True while a shot start is pending (05 F2): from the Coffee tap through
     * the upload, the guard and the pre-flush until the machine reports
     * Espresso. The Coffee button offers Stop meanwhile, which cancels it.
     */
    val shotStarting: Boolean = false,
    /** A tapped Wake is under way (the core's `WakePending`): Wake reads "Waking…". */
    val wakePending: Boolean = false,
    /** A steam, hot water or flush was asked for and hasn't begun yet (the core's flow-entry watch, #653). */
    val flowStarting: Boolean = false,
    /**
     * Whether this DE1 starts flows only from its group head (#653), as the
     * core reports it (`StartPolicyChanged`: each GhcInfo read, and a reset).
     * Settings shows it; Brew looks the same on every machine and every tap
     * sends its request (#808, #811).
     */
    val startPolicy: coffee.crema.core.StartPolicy = coffee.crema.core.StartPolicy.Unknown,
    /** The hot water after a shot (#864), as the core last said it. */
    val waterFollow: WaterFollowUi = WaterFollowUi(),
    /** A steam / hot water / flush that never began, offering Try again (#653). */
    val flowRetryOffer: FlowRetryOffer? = null,
    /** Upload progress as `"received/total"` acks while uploading, or null. */
    val profileUploadProgress: String? = null,
    // ── Machine sleep & screensaver (Settings → Display) ─────────────────────
    /** Device-local display idle preferences (#961, #880). */
    val displayIdle: DisplayIdleUi = DisplayIdleUi(),
    /** Whether the screensaver overlay is currently shown. Set by the idle
     *  checker or a live machine-sleep transition; cleared by tap-to-wake. */
    val saverVisible: Boolean = false,
    /** Brew's grind (issue 15, #488 round 2), as text: "15", "2.25", or a
     *  grind that isn't a plain number ("2.1.3"). Null = not set: Brew shows
     *  it blank and a shot records none. Read it through [brewGrindView]. */
    val qcGrind: String? = null,
    // ── Brew Log (issue #10) ─────────────────────────────────────────────
    /** The recipe runner (R12): the core's run view. */
    val recipeRun: RecipeRunUi = RecipeRunUi(),
    /** The local recipe and custom-method library (#880). */
    val brewLibrary: BrewLibraryUi = BrewLibraryUi(),
    /**
     * Queued user-facing feedback lines (imports, exports, blocked actions).
     * MainActivity surfaces them as snackbars, dequeuing via
     * [MainViewModel.consumeUserMessage] — the web shell's ToastHost equivalent.
     * A queue, not a single field, so two rapid notifications both surface.
     */
    val userMessages: List<String> = emptyList(),
    /** Result of the last on-demand release check (Settings → About,
     *  issue #36) — null until the user taps Check. */
    val updateInfo: coffee.crema.update.UpdateInfo? = null,
    /** True while a release check is in flight. */
    val updateCheckBusy: Boolean = false,
    /** The bean library — user bean bags, persisted via [LibraryStore]. */
    val beans: BeanView = rowViewOf(),
    /** The roaster directory (FK target for [beans]). Reads leave tombstones out
     *  ([roasterViewOf], #488 review SF1); [withTombstones] has every row. */
    val roasters: RoasterView = rowViewOf(),
    /** The active bean id — the Brew bean block + burn-down, or null. */
    val activeBeanId: String? = null,
    /** The grinder records (#488, review F3): bean-library rows next to the
     *  roasters, archived and tombstoned ones included (pickers show the live
     *  ones, [liveGrinders]). */
    val grinders: GrinderView = rowViewOf(),
    /** This device's active grinder (a per-device pointer like [activeBeanId],
     *  never in backups); null, or an id no live grinder has, = no grinder. */
    val activeGrinderId: String? = null,
    /** The stored containers (#670): what Devices lists. Reads leave tombstones
     *  out ([containerViewOf]); [withTombstones] has every row. */
    val containers: ContainerView = rowViewOf(),
    /** The bean currently open in the editor (`bean-edit` route), or null. */
    val editingBeanId: String? = null,
    /** The roaster open in the pushed `roaster-edit` route (phone), or null =
     *  a new-roaster draft when that route is open. */
    val editingRoasterId: String? = null,
    /** A not-yet-saved new-bean draft the full editor edits — the `bean-edit`
     *  route resolves this when [editingBeanId] names a bean not yet in [beans]
     *  (the "Add bean" → full-editor path). Committed to the library on Save. */
    val draftBean: Bean? = null,
    /** The name of the bag open in the editor that was deleted elsewhere (a
     *  sync, another device) while it was open: the editor says its changes
     *  weren't saved (PLAN follow-up 10). Null otherwise. */
    val editingBeanGone: String? = null,
    /** The profile currently open in the editor (`profile-edit` route), or null. */
    val editingProfileId: String? = null,
    /**
     * A brand-new or duplicated profile being edited but not yet saved. The editor
     * seeds from this when [editingProfileId] names a profile not yet in [profiles]
     * (New / Duplicate); null when editing an existing saved custom profile. Cleared
     * on save or cancel.
     */
    val draftProfile: CremaProfile? = null,
    /**
     * The shot history as the screens show it (#310 A3b): its counts and a
     * row by id, never a list of rows. The rows are the store's
     * ([LibraryController.historyRows]).
     */
    val history: HistoryState = HistoryState(),
    /** Visualizer sync state (account / prefs / in-flight uploads) — mirrored
     *  from [MainViewModel.visualizer]'s controller flow. */
    val visualizer: VisualizerSync.UiState = VisualizerSync.UiState(),
    /** Decent account shot-upload state (#84) — mirrored from [MainViewModel.decent]. */
    val decent: DecentSync.UiState = DecentSync.UiState(),
    /**
     * Cloud-destination state derived by [SharingController]: the catch-up
     * offer, per-shot upload targets, the "Upload N" backlog, the connected
     * serial's Decent registration, the merged activity log.
     */
    val sharing: SharingUiState = SharingUiState(),
    /** Google Drive backup state (configured / connected / busy) — mirrored from
     *  [MainViewModel.drive]'s controller flow. */
    val drive: DriveSync.UiState = DriveSync.UiState(),
    /** A shot id the History screen should select on next open (set when the Brew
     *  "Last shot" card is tapped). Consumed + cleared by HistoryScreen. */
    val pendingHistoryShotId: String? = null,
    /** A bean id the History screen should filter to on next open (the bean
     *  detail's "See all N shots"). Consumed + cleared by HistoryScreen. */
    val pendingHistoryBeanId: String? = null,
    /**
     * The persisted water-accumulation & maintenance state — counters, baselines,
     * and user-set intervals. The DE1 has no cumulative water counter, so the
     * shell integrates group flow over telemetry into [MaintenanceState.totalLitres]
     * (see [MainViewModel.applyEvent]'s Telemetry branch); persisted via
     * [MaintenanceStore]. Seeded with the fresh-install default until [loadMaintenance].
     */
    val maintenance: MaintenanceState = defaultMaintenanceState(0L),
    /**
     * The derived filter / descale / clean readouts the Settings Water section +
     * the Brew maintenance banner read, or null before the first compute. Produced
     * from [maintenance] by the pure core FFI (`maintenanceReadout`); recomputed
     * only at load, on shot/water-session completion, and after a mark action —
     * NOT per telemetry sample (that would thrash at ~25–40 Hz).
     */
    val maintenanceReadout: MaintenanceReadout? = null,
    val grinderModel: String = DefaultPrefs.grinderModel,
    /** The hub, remote and relay state ([MultiDeviceUi], #880). */
    val multiDevice: MultiDeviceUi = MultiDeviceUi(),
    /**
     * A remote's mirror slice (spec §7.2): the hub's values as last received,
     * in memory only. Non-null exactly while this device is a remote (I6). The
     * screens see it laid over this device's own values ([effective]); the VM
     * persists only the own values.
     */
    val mirror: MirroredSettings? = null,
    /** The remote → standalone confirmation (T6, spec §7.5), while it's open:
     *  "Use <hub>'s machine and brew settings on this device?". */
    val adoptPrompt: AdoptPrompt? = null,
    /**
     * Mirror overlay (issue 05), projected from [mirror] by [effective] and
     * never held in the own state: the hub's active profile, decoded for
     * **display only**, when it's a custom profile this device's own library
     * lacks. Preferred over the [activeProfileId] library lookup so the Brew
     * curve/targets/name match the hub exactly. Null = use the library. */
    val mirroredProfile: CremaProfile? = null,
    /** The raw wire JSON behind [mirroredProfile] — the full profile, which the
     *  thin [mirroredProfile] model doesn't keep: what a remote adopts into its
     *  own library when it becomes standalone. Projected with it. */
    val mirroredProfileJson: String? = null,
    /** A one-line summary of the hub's active bean (issue 05), shown on the bean
     *  chip when that bean isn't in this device's library. Projected from
     *  [mirror]; null = use the library. */
    val mirroredBeanSummary: String? = null,
    /** The hub's active bag is empty (#302): a remote's own copy of a bag can't
     *  say. Projected from [mirror]. */
    val mirroredBagEmpty: Boolean = false,
    /** A remote's copy of the hub's active grinder, from its snapshot (name and
     *  scale, display only; review F3): the hub's records aren't in this
     *  device's library. Null on a hub or a device on its own. */
    val mirroredGrinder: coffee.crema.core.Grinder? = null,
    /** A remote's view of the hub's active bag for Brew's grind (#488 S8):
     *  its id, name and the hub's saved grind for the hub's grinder, from
     *  the snapshot. Projected from [mirror]; null on a hub or a device on its own. */
    val mirroredBag: coffee.crema.core.Bean? = null,
    /** Its roaster's name: the hub's roasters aren't here. */
    val mirroredBagRoaster: String? = null,
    /** Devices' open tab: "scale" or "grinder" (#488, the web's `?tab=grinder`). In memory only. */
    val devicesTab: String = "scale",
    /** A debit just emptied a bag: the prompt after the shot (#302). */
    val bagEmptyPrompt: coffee.crema.beans.BagEmptyPrompt? = null,
    /** A user Disconnect while the machine pours waits on this question (#320). */
    val disconnectConfirm: Boolean = false,
    /** Forget asks first (#618): the device whose Forget is being asked
     *  about, or null. The words come from the core's `forget_device_text`. */
    val forgetConfirm: coffee.crema.core.ForgetKind? = null,
    /** The scales and their settings (#880: grouped), read through the
     *  same-named getters below. */
    val scales: ScalesUi = ScalesUi(),
    /** Steam from milk weight and this DE1's steam calibration (#848). */
    val steamMilk: SteamMilkUi = SteamMilkUi(),
    /** The connected grinder and its settings (#880: grouped), read through
     *  the same-named getters below. */
    val grinderDevice: GrinderDeviceUi = GrinderDeviceUi(),
    /** The history store, storage, backup and restore state (#880: grouped),
     *  read through the same-named getters below. */
    val storedData: StoredDataUi = StoredDataUi(),
    /** How the machine and a shot run (#880: grouped), read through the
     *  same-named getters below. */
    val machineSettings: MachineSettingsUi = MachineSettingsUi(),
    /** This device's own settings (#880: grouped), read through the same-named
     *  getters below. */
    val deviceSettings: DeviceSettingsUi = DeviceSettingsUi(),
    /** The DE1 as a device ([De1DeviceUi]): its address and reconnects, and what
     *  it reports about itself. */
    val de1Device: De1DeviceUi = De1DeviceUi(),
    /** Settings › Notifications (X37, #880: grouped). */
    val notifications: NotificationsUi = NotificationsUi(),
) {
    // ── Display idle preferences, read as before (#880) ──
    val screensaverAfterMin get() = displayIdle.screensaverAfterMin
    val keepScreenAwake get() = displayIdle.keepScreenAwake
    val wakeMachineWithSaver get() = displayIdle.wakeMachineWithSaver

    // ── The scales and their settings, read as before (#880) ──
    val rememberedScaleAddress get() = scales.rememberedScaleAddress
    val rememberedScaleName get() = scales.rememberedScaleName
    val scaleButtons get() = scales.scaleButtons
    val scaleTimerModes get() = scales.scaleTimerModes
    val scaleOffOnSleep get() = scales.scaleOffOnSleep
    val doseScaleOffOnSleep get() = scales.doseScaleOffOnSleep
    val showButtonFeedback get() = scales.showButtonFeedback
    val scaleButtonsNudged get() = scales.scaleButtonsNudged
    val scaleEchoed get() = scales.scaleEchoed
    val scaleVolume get() = scales.scaleVolume
    val scaleStandbyMinutes get() = scales.scaleStandbyMinutes
    val cupScale get() = scales.cupScale
    val doseScale get() = scales.doseScale
    val scaleFlowSmoothing get() = scales.scaleFlowSmoothing
    val scaleAutoStop get() = scales.scaleAutoStop
    val scaleAutoStopFor get() = scales.scaleAutoStopFor
    val scaleAntiMistouch get() = scales.scaleAntiMistouch
    val scaleActiveMode get() = scales.scaleActiveMode
    val scalePowerOn get() = scales.scalePowerOn
    val scaleOfferedModes get() = scales.scaleOfferedModes

    // ── The cup scale's fields, read as before (#880) ──
    val scaleState get() = cupScale.state
    val scaleButtonPill get() = cupScale.buttonPill
    val scaleButtonPress get() = cupScale.buttonPress
    val scaleReconnecting get() = cupScale.reconnecting
    val scaleCompanion get() = cupScale.companion
    val scaleCapabilities get() = cupScale.capabilities
    val scaleBatteryPercent get() = cupScale.batteryPercent
    val scaleName get() = cupScale.name
    val scaleModel get() = cupScale.model
    val scaleFirmware get() = cupScale.firmware
    val scaleSerial get() = cupScale.serial

    // ── The connected grinder and its settings, read as before (#880) ──
    val rememberedGrinderAddress get() = grinderDevice.rememberedGrinderAddress
    val rememberedGrinderName get() = grinderDevice.rememberedGrinderName
    val grinderLinkedAddress get() = grinderDevice.grinderLinkedAddress
    val grinderLinkedId get() = grinderDevice.grinderLinkedId
    val connectedGrinderAddress get() = grinderDevice.connectedGrinderAddress
    val connectedGrinder get() = grinderDevice.connectedGrinder
    val grinderInDevices get() = grinderDevice.grinderInDevices
    val grinderApplySettings get() = grinderDevice.grinderApplySettings
    val grinderApply get() = grinderDevice.grinderApply
    val grinderApplySeq get() = grinderDevice.grinderApplySeq
    val grinderApplyFor get() = grinderDevice.grinderApplyFor
    val grinderLiveSettings get() = grinderDevice.grinderLiveSettings
    val grinderFollow get() = grinderDevice.grinderFollow
    val grinderFollowStaleSince get() = grinderDevice.grinderFollowStaleSince

    // ── The stored data's state, read as before (#880) ──
    val restoreReport get() = storedData.restoreReport
    val interruptedRestore get() = storedData.interruptedRestore
    val keptAsideNotice get() = storedData.keptAsideNotice
    val refusedStores get() = storedData.refusedStores
    val historyLoaded get() = storedData.historyLoaded
    val historyHealth get() = storedData.historyHealth
    val historyLost get() = storedData.historyLost
    val historyError get() = storedData.historyError
    val historyFlipError get() = storedData.historyFlipError
    val historyTooNew get() = storedData.historyTooNew
    val historyUnsaved get() = storedData.historyUnsaved
    val storageLevel get() = storedData.storageLevel
    val storageNoticeDismissed get() = storedData.storageNoticeDismissed
    val fileBackupAtMs get() = storedData.fileBackupAtMs
    val backupReminderDismissedAtMs get() = storedData.backupReminderDismissedAtMs
    val freeUpSave get() = storedData.freeUpSave
    val restoreSave get() = storedData.restoreSave
    val freeUpRunning get() = storedData.freeUpRunning
    val backupProgress get() = storedData.backupProgress

    // ── The machine and shot settings, read as before (#880) ──
    val autoTare get() = machineSettings.autoTare
    val stopOnWeight get() = machineSettings.stopOnWeight
    val volumeStopWithScale get() = machineSettings.volumeStopWithScale
    val flowEstimateStop get() = machineSettings.flowEstimateStop
    val waterAfterShot get() = machineSettings.waterAfterShot
    val steamFromMilk get() = machineSettings.steamFromMilk
    val steamLearnFromStops get() = machineSettings.steamLearnFromStops
    val requireScale get() = machineSettings.requireScale
    val steamEco get() = machineSettings.steamEco
    val steamTwoTap get() = machineSettings.steamTwoTap
    val fanThresholdC get() = machineSettings.fanThresholdC
    val usbChargingMode get() = machineSettings.usbChargingMode
    val preFlush get() = machineSettings.preFlush
    val steamPurge get() = machineSettings.steamPurge
    val idleSleepMin get() = machineSettings.idleSleepMin
    val machineSchedule get() = machineSettings.machineSchedule
    val defaultDoseG get() = machineSettings.defaultDoseG
    val defaultRatio get() = machineSettings.defaultRatio
    val defaultBrewTempC get() = machineSettings.defaultBrewTempC
    val defaultPreinfuseS get() = machineSettings.defaultPreinfuseS
    val qcSteamTimeS get() = machineSettings.qcSteamTimeS
    val qcSteamFlowMlS get() = machineSettings.qcSteamFlowMlS
    val qcSteamTempC get() = machineSettings.qcSteamTempC
    val qcHotWaterTempC get() = machineSettings.qcHotWaterTempC
    val qcHotWaterVolumeMl get() = machineSettings.qcHotWaterVolumeMl
    val qcHotWaterMode get() = machineSettings.qcHotWaterMode
    val qcHotWaterTimeS get() = machineSettings.qcHotWaterTimeS
    val qcHotWaterTimeNoLimit get() = machineSettings.qcHotWaterTimeNoLimit
    val qcHotWaterRatio get() = machineSettings.qcHotWaterRatio
    val qcFlushTimeS get() = machineSettings.qcFlushTimeS
    val qcFlushTempC get() = machineSettings.qcFlushTempC
    val maxShotDurationS get() = machineSettings.maxShotDurationS
    val waterRefillPointMm get() = machineSettings.waterRefillPointMm
    val waterWarnMl get() = machineSettings.waterWarnMl

    // ── This device's own settings, read as before (#880) ──
    val themeMode get() = deviceSettings.themeMode
    val weightUnit get() = deviceSettings.weightUnit
    val tempUnit get() = deviceSettings.tempUnit
    val pressureUnit get() = deviceSettings.pressureUnit
    val volumeUnit get() = deviceSettings.volumeUnit
    val waterLevelUnit get() = deviceSettings.waterLevelUnit
    val chartChannels get() = deviceSettings.chartChannels
    val smoothPressure get() = deviceSettings.smoothPressure
    val graphBehind get() = deviceSettings.graphBehind
    val keepScreenOnBrew get() = deviceSettings.keepScreenOnBrew
    val brewCueSound get() = deviceSettings.brewCueSound
    val brewCueHaptics get() = deviceSettings.brewCueHaptics
    val grindAutoSave get() = deviceSettings.grindAutoSave
    val baristaName get() = deviceSettings.baristaName
    val showDebugPanel get() = deviceSettings.showDebugPanel
    val sleepOnQuit get() = deviceSettings.sleepOnQuit
    val keepConnectedScreenOff get() = deviceSettings.keepConnectedScreenOff
    val autoDriveBackup get() = deviceSettings.autoDriveBackup
    val driveBackupWeekly get() = deviceSettings.driveBackupWeekly
    val driveBackupWifiOnly get() = deviceSettings.driveBackupWifiOnly
    val bleSessionsKeep get() = deviceSettings.bleSessionsKeep
    val autoUpdateCheck get() = deviceSettings.autoUpdateCheck
    val lastUpdateCheckAtMs get() = deviceSettings.lastUpdateCheckAtMs
    val lastSeenLatestVersion get() = deviceSettings.lastSeenLatestVersion

    // ── The DE1 as a device, read as before (#880) ──
    val de1Firmware get() = de1Device.de1Firmware
    val de1BluetoothAddress get() = de1Device.de1BluetoothAddress
    val rememberedDe1Address get() = de1Device.rememberedDe1Address
    val de1Reconnecting get() = de1Device.de1Reconnecting
    val companionSupported get() = de1Device.companionSupported
    val de1Companion get() = de1Device.de1Companion
    val companionRequest get() = de1Device.companionRequest
    val companionDeclined get() = de1Device.companionDeclined
    val de1MachineInfo get() = de1Device.de1MachineInfo
    val serialStolen get() = de1Device.serialStolen
    val lineFreqHz get() = de1Device.lineFreqHz
    val de1Calibration get() = de1Device.de1Calibration
    val de1ShotSettings get() = de1Device.de1ShotSettings
    val waterRefillThresholdMm get() = de1Device.waterRefillThresholdMm

    // ── The local brew library, read as before (#880) ──
    val activeRecipeId get() = brewLibrary.activeRecipeId
    val lastBrewLogMethod get() = brewLibrary.lastBrewLogMethod
    val brewRecipes get() = brewLibrary.brewRecipes
    val lastRecipeByMethod get() = brewLibrary.lastRecipeByMethod
    val builtinRecipes get() = brewLibrary.builtinRecipes
    val hiddenBuiltinRecipes get() = brewLibrary.hiddenBuiltinRecipes
    val customMethods get() = brewLibrary.customMethods
    val saveMethodPrompt get() = brewLibrary.saveMethodPrompt
    val recipeMigrationNotice get() = brewLibrary.migrationNotice
}

/** Local recipe selection, library and custom methods, owned by [GuidedBrewController]
 *  (selection by [MainViewModel], persisted preferences by [SettingsController]).
 *  The run is separate ([RecipeRunUi]). */
data class BrewLibraryUi(
    /** The recipe Brew has selected (brew-modes §2): set and live means
     *  Manual. Per device, never relayed; persisted beside [MainUiState.activeProfileId]
     *  (AppPrefs.activeRecipeId). Read it through [brewView]. */
    val activeRecipeId: String? = null,
    /** The last saved Brew Log method — the log form opens on it (issue #10). */
    val lastBrewLogMethod: String? = null,
    /** The guided-brew recipe library (tombstones filtered on read). */
    val brewRecipes: List<coffee.crema.core.BrewRecipe> = emptyList(),
    /** Each used method's default recipe (method → recipe id; may name a built-in),
     *  most recently used first. Derived from the library's last-used times
     *  (recipes-unified §8): nothing stores a pointer any more. */
    val lastRecipeByMethod: Map<String, String> = emptyMap(),
    /** The bundled, credited, read-only built-in recipes (core catalogue). */
    val builtinRecipes: List<coffee.crema.core.BrewRecipe> = emptyList(),
    /** Built-in recipe ids hidden from the library + picker. */
    val hiddenBuiltinRecipes: Set<String> = emptySet(),
    /** The user's own brewing methods (`custom:<uuid>`), tombstones included. */
    val customMethods: List<coffee.crema.core.CustomBrewMethod> = emptyList(),
    /** The one-time "Save 'X' as a method?" offer after an "Other…" log. */
    val saveMethodPrompt: coffee.crema.ui.brewlog.SaveMethodPrompt? = null,
    /** "Your N guided brews are recipes now" (recipes-unified §5.1, §5.2): N,
     *  written once when the migration is, until dismissed
     *  ([GuidedBrewController.dismissMigrationNotice] hides every copy). */
    val migrationNotice: Int? = null,
    /** Recipes with no hand-brew form (a machine step, a tea): the Library
     *  lists them, the recipe editor opens them, Brew runs them (#1066). The
     *  person's own, then the built-in drinks, hidden ones included (#1488). */
    val docRecipes: List<DocRecipe> = emptyList(),
    /** Every recipe's id in the core's library order: favorites, then made last, then by name. Null: it couldn't say. */
    val libraryOrder: List<String>? = null,
    /** The recipes with a star, built-ins included (X108). */
    val favoriteRecipes: Set<String> = emptySet(),
    /** The built-ins among them with their rank, as a backup holds them. */
    val builtinPins: Map<String, UInt> = emptyMap(),
    /** Brew's phone picker as the core ranks it: favorites, then made last ([phoneRecipeRows]). Null: it couldn't say. */
    val phonePicker: List<String>? = null,
    /** What the built-in drinks' shots use now: a change changes the recipe Brew would start. */
    val drinkProfiles: coffee.crema.core.DrinkProfiles = coffee.crema.core.DrinkProfiles(),
    /** Stored recipes this build can't read (from a newer Crema, or a kind it
     *  can't guide yet): only the Library lists them, only to delete. */
    val unusableRecipes: List<UnusableRecipe> = emptyList(),
) {
    /** [rows] in the core's library order; those it doesn't list keep their place after the rest. */
    fun <T> inLibraryOrder(rows: List<T>, id: (T) -> String): List<T> {
        val at = libraryOrder?.withIndex()?.associate { (i, r) -> r to i } ?: return rows
        return rows.sortedBy { at[id(it)] ?: Int.MAX_VALUE }
    }

    /** The person's own of [docRecipes]. */
    val ownDocRecipes: List<DocRecipe> get() = docRecipes.filter { !it.builtin }

    /** [docRecipes] without the built-in drinks the person hid. */
    val visibleDocRecipes: List<DocRecipe> get() = docRecipes.filter { !it.builtin || it.id !in hiddenBuiltinRecipes }

    /** How many built-ins are hidden, hand brews and drinks. */
    val hiddenRecipeCount: Int
        get() = builtinRecipes.count { it.id in hiddenBuiltinRecipes } + docRecipes.count { it.builtin && it.id in hiddenBuiltinRecipes }
}

/** A stored recipe this build can't read, and [why]: "Needs a newer Crema". */
data class UnusableRecipe(val id: String, val name: String, val why: String)

/**
 * A recipe by id, name and method: a [BrewLibraryUi.docRecipes] row (with
 * the core's [summary] and its steps' labels, for its card and picker row),
 * or what the recipe runner shows of any recipe it brews ([asDocRecipe]).
 */
data class DocRecipe(
    val id: String,
    val name: String,
    val method: String?,
    /** The core's `recipe_summary`: method, dose and water from its hand brew; null when not read. */
    val summary: coffee.crema.core.RecipeSummary? = null,
    /** Its steps' labels, in order ("Shot", "Hot water"). */
    val stepLabels: List<String> = emptyList(),
    /** A hub's recipe on a remote (#859): its steps with their key numbers, "18 → 36 g › 130 g". */
    val chainLine: String? = null,
    /** One of the library's built-in drinks: read-only, changed only through a copy (#1488). */
    val builtin: Boolean = false,
    /** A built-in drink's one-line description. */
    val notes: String? = null,
    /** Where a built-in drink's amounts come from. */
    val credit: String? = null,
    val sourceUrl: String? = null,
    /** When a built-in drink was last made on this device. */
    val lastUsedAt: Long? = null,
) {
    /** Its method: the core's (from its hand brew), else the stored one; null for a recipe with no hand brew. */
    val methodId: String? get() = summary?.method?.takeIf { it.isNotBlank() } ?: method?.takeIf { it.isNotBlank() }

    /**
     * Its method's label, or null: a recipe with no hand brew (a shot, hot
     * water) has none, and shows its steps instead (the core's summary).
     */
    val methodName: String? get() = methodId?.let { coffee.crema.brew.methodLabel(it) }

    /** The icon picked for it, by name; null = its method's brewer, or a cup. */
    val picked: String? get() = summary?.icon

    /** "Shot → Hot water": its plan line, as a recipe card's. */
    val stepChain: String get() = stepLabels.joinToString(" → ")

    /** "15 g · 250 g water · 92 °C · ~3:00" when it has a hand brew, else null. */
    val brewLine: String? get() = brewLine(null)

    /** [brewLine] with this cup's [dose] and its water (#1215). */
    fun brewLine(dose: coffee.crema.core.BrewDoseView?): String? = summary?.takeIf { it.method.isNotBlank() && it.doseG > 0f }
        ?.withDose(dose)?.headerLine()

    /** What a picker row shows under the name: a hub recipe's chain, else the method, else the steps. */
    val pickerMeta: String get() = chainLine ?: methodName ?: stepChain

    /** Whether a search for [query] finds it; a blank one finds all. */
    fun matches(query: String): Boolean {
        val q = query.trim()
        return q.isEmpty() || listOfNotNull(name, pickerMeta, notes, credit).any { it.contains(q, ignoreCase = true) }
    }
}

/** [this] as the recipe runner shows it. */
fun coffee.crema.core.BrewRecipe.asDocRecipe(): DocRecipe = DocRecipe(id, name, method)

/** The local display idle preferences, grouped to keep MainUiState below the JVM limit. */
data class DisplayIdleUi(
    /** Idle minutes before the screensaver shows; 0 = never. Display only —
     *  machine sleep is independent. */
    val screensaverAfterMin: Int = 30,
    /** "Keep screen awake" (X41, amended 2026-12-09); the tablet default
     *  until load resolves the form factor. */
    val keepScreenAwake: coffee.crema.core.KeepScreenAwake = coffee.crema.settings.defaultKeepScreenAwake(isTablet = true),
    /** Wake a sleeping DE1 when the saver is tapped (de1app's saver button runs
     *  `start_idle`; Decenza's ScreensaverPage wakes too). OFF = the tap only
     *  dismisses; the machine stays asleep until the power button. */
    val wakeMachineWithSaver: Boolean = true,
)

/** The restore report: what a restore will do, before it does it (restore-safety PR7a). */
/** The webhook settings (#661, shared): see [coffee.crema.settings.AppPrefs.webhookEnabled]. */
data class WebhookSettingsUi(
    /** "Send webhooks"; only the device holding the DE1 sends. */
    val enabled: Boolean = coffee.crema.settings.CommonDefaults.common.webhookEnabled!!,
    /** The URL as typed; the send checks it again (the core's rule). */
    val url: String = coffee.crema.settings.CommonDefaults.common.webhookUrl!!,
    /** Which events send a webhook. */
    val events: coffee.crema.core.WebhookEvents = coffee.crema.settings.CommonDefaults.common.webhookEvents!!,
)

/** The webhook events by wire name, with their titles, in Settings order. */
val WEBHOOK_EVENT_TITLES: List<Pair<String, String>> = listOf(
    "shotCompleted" to "Shot completed",
    "machineError" to "Machine error",
    "profileUploaded" to "Profile uploaded",
    "scaleConnected" to "Scale connected",
    "de1Connected" to "DE1 connected",
)

/** Whether [event] (the wire name) is switched on; an unknown name is off. */
fun coffee.crema.core.WebhookEvents.on(event: String): Boolean = when (event) {
    "shotCompleted" -> shotCompleted
    "machineError" -> machineError
    "profileUploaded" -> profileUploaded
    "scaleConnected" -> scaleConnected
    "de1Connected" -> de1Connected
    else -> false
}

/** These switches with [event] (the wire name, `shotCompleted` …) set to [on]; an unknown name changes nothing. */
fun coffee.crema.core.WebhookEvents.with(event: String, on: Boolean): coffee.crema.core.WebhookEvents = when (event) {
    "shotCompleted" -> copy(shotCompleted = on)
    "machineError" -> copy(machineError = on)
    "profileUploaded" -> copy(profileUploaded = on)
    "scaleConnected" -> copy(scaleConnected = on)
    "de1Connected" -> copy(de1Connected = on)
    else -> this
}

data class RestoreReportUi(
    val title: String,
    val message: String,
    /** The plan's gate ([coffee.crema.core.RestorePlan.confirm]): Replace asks for the core's typed word. */
    val confirm: coffee.crema.core.ConfirmLevel,
    /** Shots in the backup deleted here, which a checkbox can bring back (0: no checkbox). */
    val bringBack: Int = 0,
    /** The checkbox is ticked: the numbers are the plan that brings them back. */
    val reviving: Boolean = false,
    /** Replace: offer a backup first, to Drive when it's connected, else to a file. */
    val offerBackUpFirst: Boolean,
    /** Its "Back up first" is running: Replace stays disarmed until it's done. */
    val backingUp: Boolean = false,
)

/**
 * Settings › Notifications (X37), one group of [MainUiState] (#880): the
 * switches ([coffee.crema.NotificationSwitches]) with Android's say. Read
 * fresh whenever Settings resumes, since Android's side changes behind
 * Crema's back.
 */
data class NotificationsUi(
    /** Android lets Crema post at all: the Android 13+ permission granted,
     *  and the app's notifications not switched off in Android's settings. */
    val allowed: Boolean = true,
    /** The master switch as stored. */
    val master: Boolean = true,
    /** Background wake updates as stored. */
    val backgroundWake: Boolean = true,
    /** The user blocked the Background wake updates channel in Android's settings. */
    val backgroundWakeBlocked: Boolean = false,
    /** Shot done as stored (#825). */
    val shotDone: Boolean = true,
    /** The user blocked the Shot done channel. */
    val shotDoneBlocked: Boolean = false,
    /** Descale due as stored (#825). */
    val descaleDue: Boolean = true,
    /** The user blocked the Descale due channel. */
    val descaleDueBlocked: Boolean = false,
) {
    /** The master switch can be changed: only while Android allows posting. */
    val masterEnabled get() = allowed

    /** A kind's switch can be changed: Android allows posting and the master is on. */
    val kindsEnabled get() = allowed && master

    /** Background wake updates can be changed. */
    val backgroundWakeEnabled get() = kindsEnabled

    /** Background wake updates as shown: a blocked channel reads as off. */
    val backgroundWakeShown get() = backgroundWake && !backgroundWakeBlocked
}

/** The cup scale's link and identity, one group of [MainUiState] (#880). */
data class CupScaleUi(
    /** Coarse state of the scale connection. */
    val state: ScaleBleManager.State = ScaleBleManager.State.IDLE,
    /** The scale-button pill on screen (drops from the top), or null. */
    val buttonPill: ScaleButtonPill? = null,
    /** The last scale-button press, for press-to-find and the rail dot's
     *  pulse; null until one. */
    val buttonPress: ScaleButtonPress? = null,
    /** The scale twin of [MainUiState.de1Reconnecting]. */
    val reconnecting: Boolean = false,
    /** The remembered scale has a companion association. */
    val companion: Boolean = false,
    /**
     * What the connected scale can do beyond reporting a bare weight, or null
     * before a scale is connected / identified. The UI gates configuration
     * controls on this descriptor — Crema is capability-driven, never
     * device-driven, so the UI never branches on the concrete scale model.
     */
    val capabilities: ScaleCapabilities? = null,
    /**
     * The scale's battery charge percentage, or null before the first reading
     * (or for a scale that does not report it). Read-only — only the Bookoo
     * reports a battery level, decoded from its weight notification.
     */
    val batteryPercent: Int? = null,
    /**
     * The connected scale's BLE advertised name (e.g. `"BOOKOO_SC 502158"`),
     * or null when no scale is connected. Captured on connect from the name
     * the scanner resolved off the peripheral's advertisement; cleared on
     * [MainViewModel.disconnectScale]. Read-only — it is the device's BLE
     * identity, not a configurable setting.
     */
    val name: String? = null,
    /** The connected scale's model as the core names it (`Scale::label()`,
     *  "Skale II", "Decent Scale"): the scale-button map's key. Null when no
     *  scale is connected. */
    val model: String? = null,
    /**
     * The connected scale's firmware version, pre-formatted `"M.m.p"` (e.g.
     * `"1.4.1"`), or null until the scale's `03 0c` serial response arrives
     * (or for a scale that does not report it). Read-only — decoded from
     * `Event.ScaleConfig.firmware_version`, the `u16` the Bookoo answers its
     * connect-time `0x0a` query with, encoded `major × 100 + minor × 10 +
     * patch`.
     */
    val firmware: String? = null,
    /**
     * The connected scale's serial number, or null until the scale's `03 0c`
     * serial response arrives (or for a scale that does not report one).
     * Read-only — taken straight from `Event.ScaleConfig.serial`.
     */
    val serial: String? = null,
)

/** The milk thermometer's slice of [MainUiState] (#853): its link, what it is
 *  called ("Decent Temp") once it answered, and why it ended without a retry. */
data class ThermometerUi(
    val link: coffee.crema.ble.ThermometerBleManager.State = coffee.crema.ble.ThermometerBleManager.State.IDLE,
    val name: String? = null,
    /** It answered before and is being brought back. */
    val reconnecting: Boolean = false,
    val problem: ThermometerProblem? = null,
) {
    /** On its way to a connection. */
    val comingUp: Boolean get() = reconnecting || link !in setOf(
        coffee.crema.ble.ThermometerBleManager.State.IDLE, coffee.crema.ble.ThermometerBleManager.State.READY, coffee.crema.ble.ThermometerBleManager.State.DISCONNECTED,
    )

    val status: String get() = when {
        link == coffee.crema.ble.ThermometerBleManager.State.READY -> "Connected"
        reconnecting -> "Reconnecting…"
        link == coffee.crema.ble.ThermometerBleManager.State.SCANNING -> "Scanning…"
        comingUp -> "Connecting…"
        else -> "Not connected"
    }
}

/** The dose scale's slice of [MainUiState] (#665): its link, the remembered
 *  device, and "Fill Brew's dose". */
data class DoseScaleUi(
    val link: coffee.crema.ble.ScaleBleManager.State = coffee.crema.ble.ScaleBleManager.State.IDLE,
    val reconnecting: Boolean = false,
    val rememberedAddress: String? = null,
    val rememberedName: String? = null,
    /** "Fill Brew's dose" (default on): off, the dose scale only shows a weight. */
    val fillBrew: Boolean = true,
    /** "Tare a dosing cup" (default off): the core tares one it recognises. */
    val tareCup: Boolean = false,
    /** "Avoid Auto when dosing" (default off): the core switches a scale in
     *  its automatic mode to another when it connects. */
    val avoidAuto: Boolean = false,
    /** The connected dose scale's capabilities (its settings, and its button
     *  layout, when its buttons reach Crema); null before it is identified. */
    val caps: coffee.crema.core.ScaleCapabilities? = null,
    /** What the connected dose scale said of its own settings. */
    val settings: DoseScaleSettings = DoseScaleSettings(),
    /** The connected dose scale's battery, percent, when it reports one. */
    val battery: Int? = null,
    /** The dose scale's model as the core names it ("Skale II"): its button
     *  map's key. */
    val model: String? = null,
    /** Its last button press, for press-to-find in its Buttons rows. */
    val lastPress: ScaleButtonPress? = null,
) {
    val connected: Boolean get() = link == coffee.crema.ble.ScaleBleManager.State.READY

    /** There is a dose scale: one remembered, or one connected. */
    val setUp: Boolean get() = rememberedAddress != null || connected
}

/** The dose scale's own settings as it last said them, or as the user just
 *  set them. Null: not said yet on this connection. */
data class DoseScaleSettings(
    val volume: Int? = null,
    val standbyMinutes: Int? = null,
    val antiMistouch: Boolean? = null,
    val activeMode: Int? = null,
    val powerOn: Int? = null,
    val offeredModes: Set<Int>? = null,
    val firmware: String? = null,
)

/** The Wake button's words. It still takes a tap while the DE1 wakes. */
fun MainUiState.wakeLabel(): String = if (wakePending) "Waking…" else "Wake"

/** What Brew's Coffee button shows (#1299): Stop while a shot runs or is
 *  starting (it also cancels a pending start), Wake while the DE1 sleeps. */
fun MainUiState.coffeeButton(): coffee.crema.core.CoffeeButton = when {
    machineStateName == MachineState.Espresso || shotStarting -> coffee.crema.core.CoffeeButton.Stop
    machineStateName == MachineState.Sleep -> coffee.crema.core.CoffeeButton.Wake
    else -> coffee.crema.core.CoffeeButton.Coffee
}
