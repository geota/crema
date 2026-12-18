package coffee.crema.ui

import coffee.crema.core.EventMaintenanceProgressInner
import coffee.crema.core.MmrRegister
import coffee.crema.core.ScaleCapabilities
import coffee.crema.core.Bean
import coffee.crema.core.Roaster
import coffee.crema.core.MaintenanceState
import coffee.crema.drive.DriveSync
import coffee.crema.core.MaintenanceReadout
import coffee.crema.beans.LibraryStore
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
import coffee.crema.maintenance.MaintenanceStore
import coffee.crema.maintenance.defaultMaintenanceState
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.MirroredSettings
import coffee.crema.visualizer.VisualizerSync
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ble.proxy.Peer
import coffee.crema.ble.proxy.RemoteClient
import coffee.crema.core.EventShotSettingsReadInner
import coffee.crema.core.StopReason
import coffee.crema.profiles.CremaProfile
import coffee.crema.core.MachineState
import coffee.crema.decent.DecentSync

/** The default preferences ([AppPrefs], built from the core's default
 *  bundle): [MainUiState]'s settings fields start from these. */
private val DefaultPrefs = AppPrefs()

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
    /** True between `ShotStarted` and `ShotCompleted` — drives resting↔extracting UI. */
    val shotInProgress: Boolean = false,
    /** A planned restore waiting on the user's yes: the report. */
    val restoreReport: RestoreReportUi? = null,
    /** A restore a kill left part-way, by its backup's name: the notice with Dismiss. */
    val interruptedRestore: String? = null,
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
    /** The DE1's own refill threshold, RAW sensor mm — reported alongside the level in the
     *  same `Event.WaterLevel` packet as [LiveTelemetry.waterLevelMm] (null before the first report / while
     *  disconnected). The shell defers to this live machine value for the
     *  "refill soon" cue rather than a hardcoded constant, matching the web
     *  shell's `waterRefillThreshold` (issue 29). */
    val waterRefillThresholdMm: Float? = null,
    /** The DE1's own steam / hot-water settings (`Event.ShotSettingsRead`) —
     *  the machine's live targets, read at connect and echoed on change. Null
     *  until the first read. Drives the mode chips' target sub-labels and the
     *  steam / hot-water timers (web `ui.de1ShotSettings` parity). */
    val de1ShotSettings: EventShotSettingsReadInner? = null,
    /** The core's resolved hot-water target (`Event.HotWaterTarget`, or a
     *  re-read after this device's own input changes): the chips and mode
     *  card show its amount. Null until the core has a dose. */
    val hotWaterTarget: coffee.crema.core.HotWaterTarget? = null,
    /** The time to ready while the DE1 heats after a wake (#671,
     *  `Event.TimeToReady`; on a remote, the hub's from its snapshot). Null
     *  before the first one: the surfaces show plain "Heating". */
    val timeToReady: coffee.crema.core.TimeToReadyView? = null,
    /** Wall-clock ms the machine should be ready, stamped from
     *  [timeToReady]'s `secs` on receipt: the saver's "ready about 7:42". */
    val timeToReadyAtWallMs: Long? = null,
    /** A remote asked "Tell me when ready" (#671): one notification on the
     *  firmware's Ready, then cleared. */
    val readyNotifyRequested: Boolean = false,
    /** Monotonic ms when the DE1 entered the current service mode (Steam /
     *  HotWater / HotWaterRinse), or null when no service mode is running. */
    val modeStartedAtMs: Long? = null,
    /**
     * The DE1's pre-formatted firmware label (e.g. `"v1.0.142 (API 4)"`), or
     * null until the machine's `Version` characteristic reply arrives.
     * Read-only — folded from `Event.Firmware.firmware_string`. Live only with
     * a connected DE1; the Settings machine rows show "—" otherwise.
     */
    val de1Firmware: String? = null,
    /** The connected DE1's Bluetooth address, for the Settings "BLE" row (the
     *  web shows the device id here); null when disconnected. */
    val de1BluetoothAddress: String? = null,
    // ── Auto-connect (per device = a remembered address) ──────────────────────
    /** The remembered DE1 address; non-null ⟺ the DE1's "Auto-connect" is ON
     *  (reconnect on drop + connect on launch). Distinct from the LIVE
     *  [de1BluetoothAddress], which is set only while actually connected. */
    val rememberedDe1Address: String? = null,
    /** The remembered scale address; non-null ⟺ the scale's Auto-connect is ON. */
    val rememberedScaleAddress: String? = null,
    /** The remembered scale's advertised name — feeds the scan-free direct
     *  reconnect (codec identify needs the name). */
    val rememberedScaleName: String? = null,
    /** The remembered grinder (same rule as the scale's), and its advertised
     *  name for the scan-free reconnect. */
    val rememberedGrinderAddress: String? = null,
    val rememberedGrinderName: String? = null,
    /** The owned grinder record linked to the grinder at [grinderLinkedAddress]. */
    val grinderLinkedAddress: String? = null,
    val grinderLinkedId: String? = null,
    /** The connected grinder's Bluetooth address while linked, else null. */
    val connectedGrinderAddress: String? = null,
    /** The connected grinder's link and identity (Devices → Grinder card). */
    val connectedGrinder: ConnectedGrinderUi = ConnectedGrinderUi(),
    /** "Show in Devices and the rail" (persisted, default off): see [showGrinderDevice]. */
    val grinderInDevices: Boolean = false,
    /** "Apply bag settings to the grinder" (persisted, default on, GW3). */
    val grinderApplySettings: Boolean = true,
    /** The last automatic grinder apply as the core words it (Brew's grind
     *  note, with Undo); null when there is none or it was dropped. */
    val grinderApply: coffee.crema.core.GrinderApplyView? = null,
    /** The pick that apply was for: the note shows only while its bag and
     *  grinder are still Brew's. */
    val grinderApplyFor: coffee.crema.core.GrinderApplyTarget? = null,
    /** What the connected, linked grinder is set to now (null with none):
     *  Brew's Save plan reads it (#1099 review). */
    val grinderLiveSettings: LinkedGrinderSettings? = null,
    /** What the scale's own buttons do (persisted, shared): see
     *  [coffee.crema.settings.AppPrefs.scaleButtons]. Empty = the defaults. */
    val scaleButtons: List<coffee.crema.core.ButtonMapEntry> = emptyList(),
    /** "Show what a press did" (persisted, shared); null = never set, read as on. */
    val showButtonFeedback: Boolean? = null,
    /** "Smooth pressure curve" (persisted, shared, X8); null = never set, read as on. */
    val smoothPressure: Boolean? = null,
    /** The webhook settings (persisted, shared, #661). One field: this class
     *  is at the JVM's limit on constructor arguments. */
    val webhooks: WebhookSettingsUi = WebhookSettingsUi(),
    /** Scale models whose first unmapped press already offered "Set up"
     *  (persisted, per device). */
    val scaleButtonsNudged: List<String> = emptyList(),
    /** A route the app asked the nav host to open (the pill's "Set up" →
     *  `scale`); the host navigates and clears it. */
    val navRequest: String? = null,
    /** Follow mode as the core reports it (`GrinderFollowChanged`): Brew's
     *  grind follows the connected grinder's collar (grinder-ble §5). */
    val grinderFollow: coffee.crema.core.GrinderFollowView = coffee.crema.core.GrinderFollowView(status = coffee.crema.core.FollowStatus.Off),
    /** When follow mode went stale (wall clock, ms), for "last seen 12:03". */
    val grinderFollowStaleSince: Long? = null,
    /** The DE1 is reconnecting (a remembered device between / during
     *  re-attempts) — the device rows show "Reconnecting…" and "Retry now". */
    val de1Reconnecting: Boolean = false,
    // ── Companion-device presence (Android CDM) ──────────────────────────────
    /** The platform supports companion-device association (else the option is hidden). */
    val companionSupported: Boolean = false,
    /** The remembered DE1 has a companion association ("Reconnect when nearby" is on). */
    val de1Companion: Boolean = false,
    /** Show the one-time "Reconnect automatically when it's nearby?" offer for this device. */
    /** The activity should launch the system association dialog for this device. */
    val companionRequest: coffee.crema.ble.companion.CompanionDevice? = null,
    /** Addresses whose offer was declined (persisted; never re-offered). */
    val companionDeclined: List<String> = emptyList(),
    /**
     * Raw MMR register values the DE1 reported, keyed by [MmrRegister]. Folded
     * from each `Event.MmrValue`; values are the **raw** 32-bit words — the UI
     * applies the per-register scaling (heater-voltage − 1000, flow-multiplier ÷
     * 1000, GHC-info bitmask, etc.). Populated by the connect-time read sweep
     * once the DE1 reaches READY; empty when disconnected, so the Settings rows
     * fall back to "—".
     */
    val de1MachineInfo: Map<MmrRegister, UInt> = emptyMap(),
    /** The connected DE1's serial is on Decent's stolen-machine list
     *  ([coffee.crema.decent.StolenSerialsCheck]) — a one-line Settings notice. */
    val serialStolen: Boolean = false,
    /**
     * The mains line frequency the core resolved (`50.0` / `60.0` Hz), or `0.0`
     * when the override is "auto-detect", or null before it is read. A pure
     * (no-BLE) core read, refreshed by the connect-time sweep. Surfaces the AC
     * mains-frequency selection in Settings → Advanced.
     */
    val lineFreqHz: Float? = null,
    /** The user's AC-frequency OVERRIDE (0 = auto-detect, 50, 60) — kept apart
     *  from the resolved [lineFreqHz] so the toggle reads "Auto" even after the
     *  detector locks a value. */
    val lineFreqOverride: Float = 0f,
    /** The DE1's temperature and pressure calibration as last read (#631):
     *  the stored `measured` value, in use and factory, per sensor. */
    val de1Calibration: Map<coffee.crema.core.CalTarget, CalibrationValues> = emptyMap(),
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
    /** Non-null when a store file was unreadable at load and was kept aside
     *  ("Couldn't read your shot history; …") — MainActivity shows it once in an
     *  action snackbar whose "Share" sends the kept-aside copies. */
    val keptAsideNotice: String? = null,
    /** The stores whose saves are being refused: the banner stays up for these. */
    val refusedStores: List<coffee.crema.persist.RefusedStore> = emptyList(),
    /** The shot history's rows have landed (#310 P3a `ui.historyLoaded`): until
     *  then History shows a skeleton, never the empty state. */
    val historyLoaded: Boolean = false,
    /** How the history's store is: a banner for lost or unavailable. */
    val historyHealth: coffee.crema.history.HistoryHealth = coffee.crema.history.HistoryHealth.LOADING,
    /** A lost store's choices: snapshot and old copy, with their dates and counts. */
    val historyLost: coffee.crema.history.LostChoices? = null,
    /** Why the history's store wouldn't open, or its migration failed (Settings). */
    val historyError: String? = null,
    /** Why the move to `history.db` didn't finish this launch (#310 A5), or null: Settings says so, and it tries again at the next launches. */
    val historyFlipError: String? = null,
    /** Shots whose row or curve couldn't be saved: a lasting banner while any remain. */
    val historyUnsaved: Set<String> = emptySet(),
    /** How full the device is (#310 P6a): a notice when getting full, a lasting banner when nearly full. */
    val storageLevel: coffee.crema.history.StorageLevel = coffee.crema.history.StorageLevel.OK,
    /** The getting-full notice was dismissed; it comes back only after the space recovers and runs low again. */
    val storageNoticeDismissed: Boolean = false,
    /** When this device last saved a backup file (a Drive copy is [drive]'s), for the backup reminder (#619). */
    val fileBackupAtMs: Long? = null,
    /** When the backup reminder was last dismissed. */
    val backupReminderDismissedAtMs: Long? = null,
    /**
     * Free up space's backup is built and waits for the user to pick where to
     * save it (#310 P6a, REVIEW-440 B1): the suggested file name. The save
     * picker opens for it; nothing is deleted until the file is written.
     */
    val freeUpSave: String? = null,
    /**
     * The restore report's "Back up first" file is built and waits for the
     * user to pick where to save it (#608): the suggested file name. The save
     * picker opens for it; the report says whether it was saved.
     */
    val restoreSave: String? = null,
    /** Free up space is backing up or deleting: the dialog's Delete stays disarmed. */
    val freeUpRunning: Boolean = false,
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
    /**
     * Whether this DE1 starts flows only from its group head (#653), as the
     * core reports it (`StartPolicyChanged`: each GhcInfo read, and a reset).
     * Settings shows it; Brew looks the same on every machine and every tap
     * sends its request (#808, #811).
     */
    val startPolicy: coffee.crema.core.StartPolicy = coffee.crema.core.StartPolicy.Unknown,
    /** A steam / hot water / flush that never began, offering Try again (#653). */
    val flowRetryOffer: FlowRetryOffer? = null,
    /** Upload progress as `"received/total"` acks while uploading, or null. */
    val profileUploadProgress: String? = null,
    /**
     * Shot-behaviour toggles surfaced in Quick Controls. Shell-managed and
     * optimistic — the core applies them via its setters but does not echo them
     * back as events, so these hold the last user choice (the same pattern the
     * scale config toggles use).
     */
    // Default ON to match [AppPrefs.autoTare] / [AppPrefs.stopOnWeight], the
    // core's own defaults, and the web shell — loadPrefs() overwrites these with
    // the persisted value at startup, but the pre-load default must not diverge.
    val autoTare: Boolean = DefaultPrefs.autoTare,
    val stopOnWeight: Boolean = DefaultPrefs.stopOnWeight,
    /** Opt-in: arm the profile's max-volume stop even while a scale is
     *  connected (Settings → Shot behaviour). Default off — volume is a
     *  no-scale fallback, never a competitor to stop-at-weight. */
    val volumeStopWithScale: Boolean = DefaultPrefs.volumeStopWithScale,
    /** Opt-in: with no scale, stop at the weight target on the core's flow
     *  estimate (Settings → Shot behaviour). Default off. */
    val flowEstimateStop: Boolean = DefaultPrefs.flowEstimateStop,
    /** Opt-in: refuse to start a shot with a weight target while no scale is
     *  connected (geota/crema#29 — de1app/reaprime's block pattern). */
    val requireScale: Boolean = DefaultPrefs.requireScale,
    val steamEco: Boolean = DefaultPrefs.steamEco,
    /** DE1 firmware two-tap steam stop (MMR `SteamTwoTapStop`): first stop tap
     *  ends steam without the wand auto-purge; a second tap purges. Written on
     *  change + re-seeded on connect (geota/crema#34). */
    val steamTwoTap: Boolean = DefaultPrefs.steamTwoTap,
    /** Fan-on temperature threshold, °C (MMR `FanThreshold`, 0..=60). Re-seeded
     *  on every connect (geota/crema#31). */
    val fanThresholdC: Float = DefaultPrefs.fanThresholdC,
    /** Tablet charging from the DE1's USB port (`"alwaysOn"`, the default as
     *  in decaid / `"smart"` / `"smartHigh"`, Decenza `BatteryManager`'s
     *  modes). Persisted; asserted on connect and every minute after by the
     *  core's USB-charger check. */
    val usbChargingMode: String = DefaultPrefs.usbChargingMode,
    /** Persisted pre-shot flush / post-steam purge preferences (not yet consumed
     *  by the shot sequence — Settings rows carry the pill until then). */
    val preFlush: Boolean = DefaultPrefs.preFlush,
    val steamPurge: Boolean = DefaultPrefs.steamPurge,
    /** Hold the screen on while a shot is pulling (Settings → Display). */
    val keepScreenOnBrew: Boolean = DefaultPrefs.keepScreenOnBrew,
    /** Guided-brew cue sound / vibration (Settings → Display + the Brew setup
     *  bell). Null = never chosen — read through [coffee.crema.ui.brewlog.BrewCueDefaults]. */
    val brewCueSound: Boolean? = null,
    val brewCueHaptics: Boolean? = null,
    /** Devices → Grinder "Save each shot's grind to its bag" (#488): personal,
     *  per device. Null = never set → off. */
    val grindAutoSave: Boolean? = null,
    // ── Machine sleep & screensaver (Settings → Display) ─────────────────────
    /** "Sleep after": idle minutes before Crema puts the DE1 to sleep, 0 =
     *  Never. The core's idle-sleep timer owns the decision (see [IdleSleepRunner]);
     *  the same setting on phone, tablet and web (default 30). */
    val idleSleepMin: Int = DEFAULT_IDLE_SLEEP_MIN,
    /** The scheduled wake / sleep (Settings → Machine sleep); null = off. */
    val machineSchedule: coffee.crema.core.MachineSchedule? = null,
    /** Device-local display idle preferences (#961, #880). */
    val displayIdle: DisplayIdleUi = DisplayIdleUi(),
    /** Put the DE1 to sleep when Crema is QUIT (task swiped from recents) —
     *  never on mere backgrounding. Best-effort; idle + primary only. */
    val sleepOnQuit: Boolean = true,
    /** Keep the DE1 connected + auto-reconnecting while the screen is OFF, via a
     *  foreground service (geota/crema#65). The EFFECTIVE value (the raw pref
     *  resolved against the form-factor default: tablet on / phone off); the
     *  service still only engages while charging. */
    val keepConnectedScreenOff: Boolean = false,
    /** Daily automatic Google Drive backup while Drive is linked (issue #36). */
    val autoDriveBackup: Boolean = true,
    /** Automatic Drive backup weekly rather than daily (#311). */
    val driveBackupWeekly: Boolean = false,
    /** Automatic backups only on an unmetered network (#311). */
    val driveBackupWifiOnly: Boolean = true,
    /** BLE sessions whose raw capture is kept (#311). */
    val bleSessionsKeep: Int = coffee.crema.ble.BleSessionRecorder.NEW_INSTALL_SESSIONS_KEEP,
    /** Daily automatic release check against GitHub — default OFF (opt-in
     *  phone-home; the manual About → Check button always works). */
    val autoUpdateCheck: Boolean = false,
    /** Epoch ms of the last automatic release-check attempt (24 h throttle). */
    val lastUpdateCheckAtMs: Long? = null,
    /** The newest version already notified about — notify once per build. */
    val lastSeenLatestVersion: String? = null,
    /** Whether the screensaver overlay is currently shown. Set by the idle
     *  checker or a live machine-sleep transition; cleared by tap-to-wake. */
    val saverVisible: Boolean = false,
    /** Brew defaults (Settings → Brew defaults) — seed new profiles + QC fallbacks.
     *  Seeded from the core's default settings bundle so web + Android share one source. */
    val defaultDoseG: Float = DefaultPrefs.defaultDoseG,
    val defaultRatio: Float = DefaultPrefs.defaultRatio,
    val defaultBrewTempC: Float = DefaultPrefs.defaultBrewTempC,
    val defaultPreinfuseS: Float = DefaultPrefs.defaultPreinfuseS,
    /** Persisted Quick-Controls steam / hot-water / flush overrides (issue 14) —
     *  seed the QC steppers + applied to the machine on change (read-modify-write). */
    val qcSteamTimeS: Float = DefaultPrefs.qcSteamTimeS,
    val qcSteamFlowMlS: Float = DefaultPrefs.qcSteamFlowMlS,
    val qcSteamTempC: Float = DefaultPrefs.qcSteamTempC,
    val qcHotWaterTempC: Float = DefaultPrefs.qcHotWaterTempC,
    val qcHotWaterVolumeMl: Float = DefaultPrefs.qcHotWaterVolumeMl,
    /** The hot-water dose's mode and the time / No limit / ratio values (the
     *  volume is [qcHotWaterVolumeMl]); the load stores them, so these are
     *  always set. Read the dose with [hotWaterDose]. */
    val qcHotWaterMode: coffee.crema.core.HotWaterMode = HotWaterUi.defaults.mode,
    val qcHotWaterTimeS: Float = HotWaterUi.defaults.timeS,
    val qcHotWaterTimeNoLimit: Boolean = HotWaterUi.defaults.timeNoLimit,
    val qcHotWaterRatio: Float = HotWaterUi.defaults.ratio,
    val qcFlushTimeS: Float = DefaultPrefs.qcFlushTimeS,
    val qcFlushTempC: Float = DefaultPrefs.qcFlushTempC,
    /** Brew's grind (issue 15, #488 round 2), as text: "15", "2.25", or a
     *  grind that isn't a plain number ("2.1.3"). Null = not set: Brew shows
     *  it blank and a shot records none. Read it through [brewGrindView]. */
    val qcGrind: String? = null,
    // ── Brew Log (issue #10) ─────────────────────────────────────────────
    /** The live guided-brew session, when one is armed/running. */
    val guidedBrew: GuidedBrewUi = GuidedBrewUi(),
    /** The recipe runner on the stage-2 boot (R12): the boot chosen and the
     *  core's run view. The facade boot keeps [guidedBrew]. */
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
    /** The backups being built, by kind, with how far each is (#310 P2a). */
    val backupProgress: Map<BackupKind, BackupProgress> = emptyMap(),
    /** Result of the last on-demand release check (Settings → About,
     *  issue #36) — null until the user taps Check. */
    val updateInfo: coffee.crema.update.UpdateInfo? = null,
    /** True while a release check is in flight. */
    val updateCheckBusy: Boolean = false,
    /** Max shot duration cap, seconds (persisted in AppPrefs; `0` = none —
     *  the default, the profile dictates shot length). Shown as a Time
     *  stop-condition on Brew + edited in Settings → Brew defaults. */
    val maxShotDurationS: Float = DefaultPrefs.maxShotDurationS,
    /**
     * Which telemetry channels the live chart draws — keys: `pressure`, `flow`,
     * `headTemp`, `mixTemp`, `weight`, `weightFlow`, `dispensedVolume`,
     * `resistance`. A local display pref toggled from Quick Controls; defaults
     * match the web (pressure / flow / weight).
     */
    val chartChannels: Set<String> = DefaultPrefs.chartChannels,
    // ── Display units (issue 44) ─────────────────────────────────────────────
    // The user's chosen display unit per dimension; everything is stored
    // canonical (g / °C / bar / ml) and routed through `Format.kt` for display.
    // Persisted in AppPrefs; defaults match the web shell.
    /** Weight unit for dose/yield/scale readouts — `"g" | "oz"`. */
    val weightUnit: String = DefaultPrefs.weightUnit,
    /** Temperature unit for every temp readout — `"C" | "F"`. */
    val tempUnit: String = DefaultPrefs.tempUnit,
    /** Pressure unit for the pressure channel — `"bar" | "psi"`. */
    val pressureUnit: String = DefaultPrefs.pressureUnit,
    /** Volume unit for water/dispensed readouts — `"ml" | "floz"`. */
    val volumeUnit: String = DefaultPrefs.volumeUnit,
    /** Water-tank readout style — `"ml" | "percent"` (geota/crema#33). */
    val waterLevelUnit: String = DefaultPrefs.waterLevelUnit,
    /** The DE1's own refill threshold, raw sensor mm — pushed to the machine at
     *  connect. Null = unset → core's 5 mm default. See [refillPointMm]. */
    val waterRefillPointMm: Float? = null,
    /** Low-water warning threshold, canonical ml (#33 follow-up). Null =
     *  unset → [WATER_WARN_DEFAULT_ML]; 0 disables. See [waterWarnThresholdMl]. */
    val waterWarnMl: Float? = null,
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
    /** Theme mode — `"system" | "light" | "dark"` (Settings), persisted. */
    val themeMode: String = DefaultPrefs.themeMode,
    val grinderModel: String = DefaultPrefs.grinderModel,
    /** Default barista stamped on new shots / brew logs (Settings). Blank = unset. */
    val baristaName: String = DefaultPrefs.baristaName,
    val showDebugPanel: Boolean = DefaultPrefs.showDebugPanel,
    // Multi-device LAN proxy (M1/M2). Live mode switches via the device picker.
    val proxyRole: String = "normal",
    val proxyPrimaryHost: String = "",
    val proxyPrimaryPort: Int = 0,
    /** Debug: a primary replays the newest capture as a fake DE1 instead of using
     *  live BT (emulator demos only; default off — see [AppPrefs.replayPrimary]). */
    val replayPrimary: Boolean = false,
    /** A remote's link is mid-redial (hub dropped) or not yet welcomed —
     *  distinguishes a reconnecting remote from a healthy one so a frozen view
     *  doesn't read as live (issue 03). Only meaningful while [proxyRole] ==
     *  "secondary". */
    val mirrorReconnecting: Boolean = false,
    /** The hub's display name while this device is a remote (issue 10), from
     *  the hub's Welcome and then its config snapshots — names the hub in the
     *  "Connected through <hub>" status. Blank when not a remote. */
    val mirroringPrimaryName: String = "",
    /** A remote's hub lists the DE1 in its roster (it holds the machine).
     *  Only meaningful while [proxyRole] == "secondary". */
    val remoteHubHasMachine: Boolean = false,
    /** A remote's re-find gave up: no hub it found proved this device's
     *  pairing ("Couldn't verify <hub>"). */
    val refindGaveUp: Boolean = false,
    /** NSD lists a remote's hub address as a device that isn't a hub any more. */
    val hubStoppedHosting: Boolean = false,
    /** This secondary was granted **view-only** (mirror, not control) by the host
     *  (issue 02) — its control attempts are refused, so the UI can say "view-only". */
    val mirrorViewOnly: Boolean = false,
    /** The hub's code-entry dialog (relay v4): a remote asks to pair. Non-null ⟺
     *  the Activity shows "Pair ‹remote›?" with the 6-digit field and the scope. */
    val pendingPairing: PairingPrompt? = null,
    /** The remotes this hub has paired (relay v4 pins), for Settings ▸ Paired
     *  devices: name, scope, last connected, Forget. */
    val pairedDevices: List<PairedDevice> = emptyList(),
    /** Seconds left in this host's pairing window; 0 = closed. */
    val pairingSecondsLeft: Int = 0,
    /** Seconds left in the pairing lockout after three wrong codes; 0 = not locked. */
    val pairingLockedSecondsLeft: Int = 0,
    /** A remote's first session since the pick hasn't been welcomed yet:
     *  "Connecting through ‹hub›…" (spec §6.1). */
    val remoteConnecting: Boolean = false,
    /** The hubs this remote has pinned (relay v4 Paired hubs). */
    val pairedHubs: List<coffee.crema.ble.proxy.RelayHubPin> = emptyList(),
    /** The remote's pairing with a hub, for the code sheet (relay v4, spec §6.1). */
    val relayPairing: coffee.crema.ble.proxy.PairingState = coffee.crema.ble.proxy.PairingState.Idle,
    /** The relay keys couldn't be read this start: the relay is off until a restart. */
    val relayKeysUnavailable: Boolean = false,
    /** With [relayKeysUnavailable]: the keys file is damaged, and only Reset pairing key gets past it. */
    val relayKeysDamaged: Boolean = false,
    /** The pairing key was reset (a definitive loss): the one-time notice. */
    val relayKeyResetNotice: Boolean = false,
    /** The v3 upgrade: this remote pairs again before it dials. */
    val relayNeedsRepair: Boolean = false,
    /** The v3 upgrade: this hub's one-time "pair your phones again" banner. */
    val relayUpgradeNotice: Boolean = false,
    /** Remotes connected through THIS device while it's the hub: the
     *  read-only "Remotes connected" list. */
    val remotes: List<RemoteClient> = emptyList(),
    /** On a normal device: a discovered hub (not this device) whose NSD
     *  advertisement says it holds the DE1. Unauthenticated, so only advice:
     *  the connect surfaces and the Hub mode switch warn, and name it only
     *  when [isVerifiedHub]. Null in the other roles. */
    val hubHoldingMachine: Peer? = null,
    /** This device holds a pairing secret for its pinned hub (the target at
     *  [proxyPrimaryHost]): what [isVerifiedHub] checks a discovered hub against. */
    val pairedHubPinned: Boolean = false,
    /** A host whose identity changed (it couldn't prove this device's pairing),
     *  as (host id, name): non-null ⟺ the Activity offers to forget it. */
    val changedHost: Pair<String, String>? = null,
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
    /** The scale settings the connected scale's weight stream has reported
     *  (Bookoo): a remote knows those values (A16–A18, A21); cleared with
     *  the scale's session. */
    val scaleEchoed: Set<coffee.crema.settings.Setting> = emptySet(),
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
    /** Devices' open tab: "scale" or "grinder" (#488, the web's `?tab=grinder`). In memory only. */
    val devicesTab: String = "scale",
    /** A debit just emptied a bag: the prompt after the shot (#302). */
    val bagEmptyPrompt: coffee.crema.beans.BagEmptyPrompt? = null,
    /** A user Disconnect while the machine pours waits on this question (#320). */
    val disconnectConfirm: Boolean = false,
    /** Forget asks first (#618): the device whose Forget is being asked
     *  about, or null. The words come from the core's `forget_device_text`. */
    val forgetConfirm: coffee.crema.core.ForgetKind? = null,
    /** Crema instances discovered on the LAN (NSD) — the device picker's list. */
    val peers: List<Peer> = emptyList(),
    /** Local network access (API 37+) for the hub and remotes; the picker
     *  offers Allow while it is missing ([LocalNetworkGate]). */
    val localNetwork: LocalNetworkAccess = LocalNetworkAccess.GRANTED,
    /**
     * The scale beeper-volume step (0..5) the UI currently shows.
     *
     * Two-way: it follows the scale's live value, decoded from every Bookoo
     * weight notification (`Event.ScaleReading.device_volume`), and is also
     * updated optimistically the moment the user changes the control — the
     * stream then catches up. Starts at [DEFAULT_SCALE_VOLUME] until the first
     * reading arrives.
     */
    val scaleVolume: Int = DEFAULT_SCALE_VOLUME,
    /**
     * The scale auto-standby timeout (minutes) the UI currently shows.
     *
     * Two-way like [scaleVolume]: it follows the scale's live value
     * (`Event.ScaleReading.device_standby`) and is updated
     * optimistically on user change. Starts at [DEFAULT_SCALE_STANDBY_MINUTES].
     */
    val scaleStandbyMinutes: Int = DEFAULT_SCALE_STANDBY_MINUTES,
    /** The dose scale beside the grinder (#665). One field: this class is at
     *  the JVM's constructor-size limit. */
    /** The cup scale's link and identity (#880: grouped, read through the
     *  same-named getters below or [cupScale]). */
    val cupScale: CupScaleUi = CupScaleUi(),
    val doseScale: DoseScaleUi = DoseScaleUi(),
    /** Settings › Notifications (X37, #880: grouped). */
    val notifications: NotificationsUi = NotificationsUi(),
    /**
     * Whether the scale's flow smoothing toggle is shown as on.
     *
     * Two-way like [scaleVolume]: the Bookoo echoes its real flow-smoothing
     * state in every weight notification (`Event.ScaleReading.device_flow_smoothing`),
     * so the toggle follows that live value; it is also updated optimistically
     * the moment the user flips the control, after which the stream confirms
     * it. Starts off until the first reading arrives.
     */
    val scaleFlowSmoothing: Boolean = false,
    /**
     * The scale's currently selected auto-stop mode id (`0` = Flow-Stop, `1` =
     * Cup-Removal), or `null` until the first reading arrives (or for a scale
     * that does not report it).
     *
     * Two-way like [scaleFlowSmoothing]: the Bookoo echoes its real auto-stop
     * mode in every weight notification (`Event.ScaleReading.device_auto_stop`),
     * so the selector highlights that live value; it is also updated
     * optimistically the moment the user picks a mode, after which the stream
     * confirms it.
     */
    val scaleAutoStop: Int? = null,
    /**
     * The auto-stop mode id last set for each of the scale's
     * `ScaleCapabilities.auto_stop_targets` (target id → mode id): a Bookoo
     * Ultra on firmware 4+ sets timing and ratio mode separately. The scale
     * doesn't echo these, so this is what Crema set this connection.
     */
    val scaleAutoStopFor: Map<Int, Int> = emptyMap(),
    /**
     * Whether the scale's anti-mistouch toggle is shown as on.
     *
     * Two-way like [scaleFlowSmoothing]: the Bookoo reports its real
     * anti-mistouch state on its `ff12` command channel — in the `03 0c` serial
     * response to a connect-time query and after every anti-mistouch write
     * (`Event.ScaleConfig.anti_mistouch`) — so the toggle follows that live
     * value; it is also updated optimistically the moment the user flips the
     * control, after which the response confirms it. Starts off until the
     * first `ScaleConfig` arrives.
     */
    val scaleAntiMistouch: Boolean = false,
    /**
     * The scale's active display-mode index (`0` = Flow-Rate, `1` = Timer,
     * `2` = Auto), or `null` until the first `ff12` settings response arrives.
     *
     * Two-way like [scaleAutoStop]: the Bookoo reports its active mode on its
     * `ff12` command channel in the `03 0e` settings response
     * (`Event.ScaleConfig.active_mode`), so the mode selector highlights that
     * live value; it is also updated optimistically the moment the user picks
     * a mode, after which the response confirms it.
     */
    val scaleActiveMode: Int? = null,
) {
    // ── Display idle preferences, read as before (#880) ──
    val screensaverAfterMin get() = displayIdle.screensaverAfterMin
    val keepScreenAwake get() = displayIdle.keepScreenAwake
    val wakeMachineWithSaver get() = displayIdle.wakeMachineWithSaver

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
 *  The active guided session is separate ([GuidedBrewUi]). */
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
    /** Stored recipes today's guided-brew screens can't show (a machine step,
     *  a tea): the Library lists them, the recipe editor opens them, and on
     *  the recipe boot Brew runs them (#1066). */
    val docRecipes: List<DocRecipe> = emptyList(),
)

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
) {
    /** Its method: the core's (from its hand brew), else the stored one; null for a recipe with no hand brew. */
    val methodId: String? get() = summary?.method?.takeIf { it.isNotBlank() } ?: method?.takeIf { it.isNotBlank() }

    /**
     * Its method's label, or null: a recipe with no hand brew (a shot, hot
     * water) has none, and shows its steps instead (the core's summary).
     */
    val methodName: String? get() = methodId?.let { coffee.crema.brew.methodLabel(it) }

    /** Its method's icon; a cup for a recipe with no method. */
    val icon: String get() = coffee.crema.brew.methodIcon(methodId)

    /** "Shot → Hot water": its plan line, as a recipe card's. */
    val stepChain: String get() = stepLabels.joinToString(" → ")

    /** "15 g · 250 g water · 92 °C · ~3:00" when it has a hand brew, else null. */
    val brewLine: String? get() = summary?.takeIf { it.method.isNotBlank() && it.doseG > 0f }?.headerLine()

    /** What a picker row shows under the name: the method, else the steps. */
    val pickerMeta: String get() = methodName ?: stepChain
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

/** The dose scale's slice of [MainUiState] (#665): its link, the remembered
 *  device, and "Fill Brew's dose". */
data class DoseScaleUi(
    val link: coffee.crema.ble.ScaleBleManager.State = coffee.crema.ble.ScaleBleManager.State.IDLE,
    val reconnecting: Boolean = false,
    val rememberedAddress: String? = null,
    val rememberedName: String? = null,
    /** "Fill Brew's dose" (default on): off, the dose scale only shows a weight. */
    val fillBrew: Boolean = true,
    /** The connected dose scale's capabilities (its button layout, when its
     *  buttons reach Crema); null before it is identified. */
    val caps: coffee.crema.core.ScaleCapabilities? = null,
    /** The connected dose scale's battery, percent, when it reports one. */
    val battery: Int? = null,
    /** The dose scale's model as the core names it ("Skale II"): its button
     *  map's key. */
    val model: String? = null,
    /** Its last button press, for press-to-find in its Buttons rows. */
    val lastPress: ScaleButtonPress? = null,
)
