package coffee.crema.settings

import android.content.Context
import coffee.crema.core.CommonSettings
import coffee.crema.core.HotWaterDose
import coffee.crema.core.GraphBehind
import coffee.crema.core.HotWaterMode
import coffee.crema.core.StoredHotWater
import coffee.crema.core.initialHotWaterDose
import coffee.crema.persist.eraseStore
import coffee.crema.persist.inSaveOrder
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.loadStore
import coffee.crema.persist.SaveFloor
import coffee.crema.persist.saveItem
import coffee.crema.persist.saveStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import coffee.crema.core.defaultCommonSettingsJson
import coffee.crema.core.resetSettingsJson
import coffee.crema.core.sanitizeCommonSettingsJson
import kotlinx.serialization.descriptors.elementNames
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.jsonObject
import java.io.File

/*
 * App preferences — the user's display/behaviour settings, persisted via the
 * same file-JSON pattern as the bean library and shot history.
 *
 * v1 holds just the theme mode; units (weight/temp/pressure) and other prefs are
 * additive later (older records deserialise cleanly via defaults).
 */

/** Decodes the core's settings JSON (the typeshare'd [CommonSettings]). */
private val coreSettingsJson = Json { ignoreUnknownKeys = true }

/**
 * The core's default settings bundle (`default_common_settings`, the one both
 * shells build their defaults from), decoded once. The [AppPrefs] defaults
 * read it, so Android holds no copy of the shared defaults. Its "unset reads
 * as" fields are resolved; the unsets that mean something (`idleSleepMin`,
 * `brewCue*`, the water thresholds, `baristaName`) stay null.
 */
internal object CommonDefaults {
    val common: CommonSettings by lazy {
        // The core is required to run at all; if its native library can't
        // load, fail here with a plain reason rather than a bare link error
        // from deep inside the first AppPrefs() construction.
        val json = try {
            defaultCommonSettingsJson()
        } catch (e: Throwable) {
            throw IllegalStateException("The Crema core (libde1_ffi) didn't load, so the settings defaults are unavailable", e)
        }
        coreSettingsJson.decodeFromString(CommonSettings.serializer(), json)
    }
}

/** Read any settings blob through the core's `sanitize_common_settings`: a
 *  wrong-typed field falls back to its default without dropping the rest, and
 *  bad values are repaired. */
fun sanitizeCommonSettings(blob: JsonElement): CommonSettings =
    coreSettingsJson.decodeFromString(CommonSettings.serializer(), sanitizeCommonSettingsJson(blob.toString()))

/** [sanitizeCommonSettings] for a typed [CommonSettings]. */
fun sanitizeCommonSettings(c: CommonSettings): CommonSettings =
    sanitizeCommonSettings(coreSettingsJson.encodeToJsonElement(CommonSettings.serializer(), c))

/** "Restore defaults" — the core's `reset_settings`: these prefs with every
 *  common setting back to its default except the weight unit; the line
 *  frequency [lineFrequencyHz] (the override, `0` = auto) is kept too and
 *  returned for the caller to apply. Platform extras are untouched. */
fun AppPrefs.resetCommon(lineFrequencyHz: Float): Pair<AppPrefs, Float> {
    val out = coreSettingsJson.parseToJsonElement(
        resetSettingsJson(coreSettingsJson.encodeToString(CommonSettings.serializer(), toCommonSettings()), lineFrequencyHz),
    ).jsonObject
    val common = coreSettingsJson.decodeFromJsonElement(CommonSettings.serializer(), out.getValue("common"))
    val hz = (out["lineFrequencyHz"] as? JsonPrimitive)?.floatOrNull ?: 0f
    return copy(idleSleepMin = common.idleSleepMin?.toInt()).withCommonSettings(common) to hz
}

@Serializable
data class AppPrefs(
    /** `"system" | "light" | "dark"` — drives CremaTheme. Defaults to dark
     *  (the machine app is dark-skinned). */
    val themeMode: String = CommonDefaults.common.themeMode,
    /** Max shot duration cap, seconds (`0` = none). Pushed to the core on load
     *  + shown as a Time stop-condition on Brew. Defaults OFF — the profile
     *  dictates shot length; a silent 45 s cap truncated long profiles with no
     *  cue (geota/crema#32). Existing users keep their saved value. */
    val maxShotDurationS: Float = CommonDefaults.common.maxShotDurationS,
    // ── Shot behaviour (re-applied to the core on launch) ────────────────────
    /** Auto-tare the scale on shot start. Defaults ON to match the core's own
     *  default ([CremaCore] `auto_tare = true`) and the web shell (which
     *  defaults `autoTareOnShotStart` true). Android historically defaulted
     *  false, so a fresh install silently shipped auto-tare DISABLED — the scale
     *  never zeroed at shot start, unlike web. Existing users keep their saved
     *  value (this only changes the no-prefs / absent-key default). */
    val autoTare: Boolean = CommonDefaults.common.autoTare,
    /** Stop the shot at the yield target (stop-on-weight). Defaults ON for the
     *  same web/core parity reason as [autoTare] (web defaults `stopOnWeight`
     *  true); a no-op when no scale or yield target is present. */
    val stopOnWeight: Boolean = CommonDefaults.common.stopOnWeight,
    /** Opt-in: arm the profile's max-volume stop even while a scale is
     *  connected. Default off — volume is a no-scale fallback, never a
     *  competitor to stop-at-weight (reference-app consensus; the firmware's
     *  own tail volume stop is never uploaded either way). */
    val volumeStopWithScale: Boolean = CommonDefaults.common.volumeStopWithScale!!,
    /** Opt-in: with no scale connected, stop at the weight target on the cup
     *  weight the core estimates from the DE1's flow. Default OFF. Shared
     *  ([CommonSettings.flowEstimateStop], unset when off). */
    val flowEstimateStop: Boolean = false,
    /** "Hot water after the shot" (#864), opt-in. Shared
     *  ([CommonSettings.waterAfterShot], unset when off). The core decides
     *  whether this DE1 and this build may have it. */
    val waterAfterShot: Boolean = false,
    /** "Steam from milk weight" (#847): a milk weigh sets the steam time.
     *  Default ON. Shared ([CommonSettings.steamFromMilk], unset when on). */
    val steamFromMilk: Boolean = true,
    /** Opt-in: "Learn from my stops" (#848). Default OFF. Shared
     *  ([CommonSettings.steamLearnFromStops], unset when off). */
    val steamLearnFromStops: Boolean = false,
    /** Opt-in: refuse to start a shot when stop-at-weight would arm (a weight
     *  target resolves) but no scale is connected — the de1app
     *  `start_espresso_only_if_scale_connected` / reaprime `blockOnNoScale`
     *  pattern, both also default-off (geota/crema#29). Off = warn
     *  non-blockingly instead. */
    val requireScale: Boolean = CommonDefaults.common.requireScale!!,
    val steamEco: Boolean = CommonDefaults.common.steamEco,
    /** DE1 firmware two-tap steam stop (MMR `SteamTwoTapStop`): first stop tap
     *  ends steam without the wand auto-purge; a second tap purges. Written on
     *  change + re-seeded on connect (geota/crema#34). */
    val steamTwoTap: Boolean = CommonDefaults.common.steamTwoTap!!,
    /** Fan-on temperature threshold, °C (MMR `FanThreshold`, 0..=60 —
     *  de1app/Decenza's range; 55 splits their 60 and reaprime's 50).
     *  Re-seeded on every connect — the DE1 boots with a low firmware
     *  default, so without this the fan runs near-constantly
     *  (geota/crema#31). */
    val fanThresholdC: Float = CommonDefaults.common.fanThresholdC!!,
    /** Tablet charging from the DE1's USB port (Decenza `BatteryManager`
     *  modes): `"alwaysOn"` (the default, as decaid), `"smart"` (55–65 %) or
     *  `"smartHigh"` (90–95 %). Asserted on connect and every minute after. */
    val usbChargingMode: String = CommonDefaults.common.usbChargingMode!!,
    /** Flush the group before each shot. */
    val preFlush: Boolean = CommonDefaults.common.preFlush,
    /** Run a short group flush after steaming (app-level; distinct from the
     *  firmware's own wand purge — see [steamTwoTap]). */
    val steamPurge: Boolean = CommonDefaults.common.steamPurge,
    // ── Units (issue 44) ──────────────────────────────────────────────────────
    /** Weight unit for dose/yield/scale readouts — `"g" | "oz"`. */
    val weightUnit: String = CommonDefaults.common.weightUnit,
    /** Temperature unit for every temp readout — `"C" | "F"`. */
    val tempUnit: String = CommonDefaults.common.tempUnit,
    /** Pressure unit for the pressure channel — `"bar" | "psi"`. */
    val pressureUnit: String = CommonDefaults.common.pressureUnit,
    /** Volume unit for water/dispensed readouts — `"ml" | "floz"`. */
    val volumeUnit: String = CommonDefaults.common.volumeUnit,
    /** Water-tank readout style — `"ml" | "percent"` (geota/crema#33). */
    val waterLevelUnit: String = CommonDefaults.common.waterLevelUnit!!,
    /** Low-water warning threshold, canonical ml (geota/crema#33 follow-up).
     *  Null = unset → the 110 ml (~10%) default; 0 disables. The Settings
     *  row dials it in [waterLevelUnit]. */
    val waterWarnMl: Float? = null,
    /** The DE1's own refill threshold, RAW sensor mm — pushed to the machine at
     *  connect (geota/crema#47). Null = unset → core's 5 mm default, matching
     *  de1app and Decenza. */
    val waterRefillPointMm: Float? = null,
    // ── Display ──────────────────────────────────────────────────────────────
    /** Live-chart channel keys (Quick Controls chart strip). */
    val chartChannels: Set<String> = CommonDefaults.common.chartChannels.toSet(),
    /** Hold FLAG_KEEP_SCREEN_ON while a shot is pulling. */
    val keepScreenOnBrew: Boolean = CommonDefaults.common.keepScreenOnBrew,
    /** Guided-brew cue sound (issue #10). Null = never chosen → off
     *  ([coffee.crema.ui.brewlog.BrewCueDefaults]); only a toggle stores a value. */
    val brewCueSound: Boolean? = null,
    /** Guided-brew cue vibration. Null = never chosen → on. */
    val brewCueHaptics: Boolean? = null,
    /** "Save each shot's grind to its bag" (#488, Devices → Grinder). Null = never set → off. */
    val grindAutoSave: Boolean? = null,
    /** "Show in Devices and the rail" (Devices → Grinder): a Bluetooth
     *  grinder gets a row in the Devices sheet and a dot on the tablet rail.
     *  Default OFF. Shared ([CommonSettings.grinderInDevices]), so a backup
     *  restores it on either shell, off as well as on. */
    val grinderInDevices: Boolean = false,
    /** "Apply bag and recipe settings to the grinder" (Devices → Grinder, grind-by-weight
     *  GW3): a bag pick sets the grinder's preset and speeds, with Undo on
     *  Brew. Default ON. Shared ([CommonSettings.grinderApplySettings]). */
    val grinderApplySettings: Boolean = true,
    // ── Scale buttons (scale-buttons.md, #672) ──────────────────────────────
    /** What the scale's own buttons do: entries keyed by model, role, button,
     *  long press and context; empty = the core's defaults (circle / O =
     *  Tare, square / [] = Nothing). Shared ([CommonSettings.scaleButtons]),
     *  so a backup restores it on either shell; pushed to the core with
     *  `setScaleButtons`. */
    val scaleButtons: List<coffee.crema.core.ButtonMapEntry> = emptyList(),
    /** "Shot timer on the scale" (#1513): the mode a shot switches each kind
     *  of scale to; empty = none is switched. Shared
     *  ([CommonSettings.scaleTimerModes], unset when empty); pushed to the
     *  core with `setScaleTimerModes`. */
    val scaleTimerModes: List<coffee.crema.core.ScaleTimerMode> = emptyList(),
    /** "Turn the scale off when the DE1 sleeps", for the brew scale and for
     *  the dose scale (shared, unset when off); pushed to the core with
     *  `setScaleOffOnSleep`. */
    val scaleOffOnSleep: Boolean = false,
    val doseScaleOffOnSleep: Boolean = false,
    /** "Show what a press did" (the pill). Null = never set, read as on.
     *  Shared ([CommonSettings.showButtonFeedback]). */
    val showButtonFeedback: Boolean? = null,
    /** "Smooth pressure curve" on the live chart (X8, #630). Null = never
     *  set, read as on. Shared ([CommonSettings.smoothPressure]). */
    val smoothPressure: Boolean? = null,
    /** "Behind the graph": the earlier shot drawn behind the live lines. Null =
     *  never set, read as nothing. Shared ([CommonSettings.graphBehind]). */
    val graphBehind: GraphBehind? = null,
    /** "Send webhooks" (#661, X19). Shared ([CommonSettings.webhookEnabled]);
     *  only the device holding the DE1 sends. A restore never applies the
     *  backup's webhook values without the user's OK. */
    val webhookEnabled: Boolean = CommonDefaults.common.webhookEnabled!!,
    /** The webhook URL as typed; the send checks it again (the core's rule). */
    val webhookUrl: String = CommonDefaults.common.webhookUrl!!,
    /** Which events send a webhook. */
    val webhookEvents: coffee.crema.core.WebhookEvents = CommonDefaults.common.webhookEvents!!,
    /** The scale models whose first unmapped press already showed "Set up"
     *  (once per model). Platform extra: per device, never backed up. */
    val scaleButtonsNudged: List<String> = emptyList(),
    /** The AC mains frequency pin (#651): 0 = Auto, else 50 / 60. A
     *  per-device platform setting, outside the shared settings; handed to
     *  the core at start before any telemetry, so a pin survives a relaunch.
     *  It rides in the backup's Android `_shell` blob, as web's does. */
    val lineFrequencyOverride: Float = 0f,
    // ── Machine sleep ────────────────────────────────────────────────────────
    /** "Sleep after": idle minutes before Crema puts the DE1 to sleep — one
     *  of the core's `idleSleepChoices()`, 0 = Never (de1app
     *  `screen_saver_delay`, Decenza `autoSleepMinutes`). Cross-shell
     *  (`CommonSettings.idleSleepMin`). Null = never set: [SettingsStore.load]
     *  migrates it from the old screensaver coupling, or uses the default (30). */
    val idleSleepMin: Int? = null,
    /** The scheduled wake / sleep ([CommonSettings.machineSchedule]); null =
     *  never set, read as off. Shared, so a backup restores it on either shell. */
    val machineSchedule: coffee.crema.core.MachineSchedule? = null,
    // ── Screensaver (platform extras — deliberately NOT in CommonSettings; the
    // backup design keeps screensaver per-shell) ───────────────────────────────
    /** Idle minutes before the screensaver shows; 0 = never. Display only — the
     *  machine's sleep is [idleSleepMin]'s. Null = never set: the form-factor
     *  default ([defaultScreensaverAfterMin]). */
    val screensaverAfterMin: Int? = null,
    /** "Keep screen awake" (X41, amended 2026-12-09). Null = never set, or an
     *  old or unreadable value: the form-factor default
     *  ([defaultKeepScreenAwake]). */
    val keepScreenAwake: coffee.crema.core.KeepScreenAwake? = null,
    /** LEGACY, read only to migrate into [idleSleepMin]: the old "Sleep machine
     *  with screensaver" coupling, the only app-side idle sleep before the
     *  idle timer. No longer shown or acted on. */
    val sleepMachineWithSaver: Boolean = true,
    /** Wake a sleeping DE1 when the saver is dismissed; OFF = the tap only
     *  clears the overlay and the machine stays asleep. */
    val wakeMachineWithSaver: Boolean = true,
    /** Put the DE1 to sleep when Crema is QUIT (task swiped from recents) —
     *  never on mere backgrounding. Best-effort (see `QuitSleep`); only
     *  fires while the machine is idle and this device is the primary.
     *  Platform extra — the swipe-away signal is Android-only. */
    val sleepOnQuit: Boolean = true,
    /** Keep the DE1 connected — and auto-reconnecting — while the screen is OFF,
     *  via a foreground service (geota/crema#65). `null` = unset → use the
     *  form-factor default (ON for tablets, OFF for phones). When effectively ON
     *  the service still only engages while the device is on external power, so a
     *  battery device never drains and never shows the notification unless it's
     *  charging. Platform extra — Android-only, per-device. */
    val keepConnectedScreenOff: Boolean? = null,
    /** Show the inline debug / event-log panel in Settings → Advanced
     *  (web `showDebugPanel`). */
    val showDebugPanel: Boolean = CommonDefaults.common.showDebugPanel,
    /** Daily automatic Google Drive backup while Drive is linked (issue #36).
     *  Platform extra — per-device like the screensaver, not in
     *  CommonSettings. Default ON: linking Drive expresses backup intent,
     *  and the toggle is a no-op until it's linked. */
    val autoDriveBackup: Boolean = true,
    /** Automatic Drive backup weekly rather than daily (#311). Per-device. */
    val driveBackupWeekly: Boolean = false,
    /** Automatic backups only on an unmetered network (#311): off it, one is
     *  skipped without stamping, and checked again at the next launch. */
    val driveBackupWifiOnly: Boolean = true,
    /** BLE sessions whose raw capture is kept (#311): a count,
     *  [coffee.crema.ble.BleSessionRecorder.SESSIONS_OFF] or `SESSIONS_ALL`.
     *  A new install keeps 50; one from before the setting keeps today's 10. */
    val bleSessionsKeep: Int = coffee.crema.ble.BleSessionRecorder.NEW_INSTALL_SESSIONS_KEEP,
    /** Daily automatic release check against GitHub (issue #36 follow-up).
     *  Default OFF — Crema never phones home unless the user opts in; the
     *  manual About → Check button always works. Platform extra (update
     *  checking is Android-only; web auto-deploys). */
    val autoUpdateCheck: Boolean = false,
    /** Epoch ms of the last automatic release-check ATTEMPT — stamped up
     *  front so a failing check retries tomorrow, not on every launch. */
    val lastUpdateCheckAtMs: Long? = null,
    /** The newest version the user was already notified about, so a new
     *  build notifies exactly once. */
    val lastSeenLatestVersion: String? = null,
    /** The method of the last saved Brew Log entry — the log form opens on
     *  it (issue #10; the web keeps the same per-device memory in
     *  localStorage). Null = never logged; the core then opens on pourover. */
    val lastBrewLogMethod: String? = null,
    // ── Brew defaults (seed new profiles + the Quick-Controls fallbacks) ─────
    val defaultDoseG: Float = CommonDefaults.common.defaultDoseG,
    val defaultRatio: Float = CommonDefaults.common.defaultRatio,
    val defaultBrewTempC: Float = CommonDefaults.common.defaultBrewTempC,
    val defaultPreinfuseS: Float = CommonDefaults.common.defaultPreinfuseS,
    /** The pre-#488 Settings grinder (web `grinderModel`): read once, by the
     *  grinder library's migration. Nothing else reads it (REVIEW-FINAL S3). */
    val grinderModel: String = CommonDefaults.common.grinderModel,
    /** Default barista name (web `baristaName`) — stamped on each new shot and
     *  brew log. Blank = unset. */
    val baristaName: String = CommonDefaults.common.baristaName.orEmpty(),
    // ── Quick-Controls steam / hot-water / flush (issue 14) ──────────────────
    /** Persisted QC overrides for the machine's steam / hot-water / flush params.
     *  These stick (no throwaway state) and take priority; on change they're
     *  applied to the machine via read-modify-write (the machine's reported
     *  timeouts / espresso volume / group temp are preserved). Defaults mirror
     *  the former QuickControls seed values. */
    val qcSteamTimeS: Float = CommonDefaults.common.qcSteamTimeS,
    val qcSteamFlowMlS: Float = CommonDefaults.common.qcSteamFlowMlS,
    val qcSteamTempC: Float = CommonDefaults.common.qcSteamTempC,
    val qcHotWaterTempC: Float = CommonDefaults.common.qcHotWaterTempC,
    val qcHotWaterVolumeMl: Float = CommonDefaults.common.qcHotWaterVolumeMl,
    /** The hot-water dose mode, and the time / No limit / ratio values (the
     *  volume is [qcHotWaterVolumeMl]). Null in a `prefs.json` from before the
     *  modes, until [SettingsStore.load] stores the core's answer once. Read
     *  the dose with [hotWaterDose]. */
    val qcHotWaterMode: HotWaterMode? = null,
    val qcHotWaterTimeS: Float? = null,
    val qcHotWaterTimeNoLimit: Boolean? = null,
    val qcHotWaterRatio: Float? = null,
    val qcFlushTimeS: Float = CommonDefaults.common.qcFlushTimeS,
    val qcFlushTempC: Float = CommonDefaults.common.qcFlushTempC,
    /** Brew's grind (issue 15, #488 round 2), as text. Null = not set: Brew
     *  shows it blank and shots record no grind until the user sets it; once
     *  set it sticks and is recorded onto each shot. An older file's number
     *  reads as its digits. */
    @Serializable(with = coffee.crema.beans.GrindTextSerializer::class)
    val qcGrind: String? = null,
    // ── Session restore ──────────────────────────────────────────────────────
    /** The last active profile id, restored on launch (web `crema.profiles.activeId`). */
    val activeProfileId: String? = null,
    /** The user cleared the profile (deleted or hid the active one): no
     *  profile is picked on launch. Absent/false is a fresh install's or a
     *  kept selection, which seeds the first profile (PLAN follow-up 5). */
    val profileCleared: Boolean = false,
    /** The recipe Brew has selected (brew-modes §2; web
     *  `crema.brew.recipeId`): set means Manual. Absent in a file from before
     *  brew modes, which reads as the profile alone (Espresso). Per device. */
    val activeRecipeId: String? = null,
    // ── Connection (auto-connect is per-device = a remembered address) ───────
    /** Remembered DE1 Bluetooth address — the auto-connect target (reconnect on
     *  an unexpected drop + connect on launch). Non-null ⟺ the DE1's
     *  "Auto-connect" is ON; turning the toggle OFF clears it (forget). */
    val de1Address: String? = null,
    /** Remembered scale Bluetooth address (same per-device auto-connect rule). */
    val scaleAddress: String? = null,
    /** The remembered scale's advertised name — lets a background reconnect
     *  connect DIRECTLY by address (no scan; Android throttles unfiltered
     *  scans to zero with the screen off, reaprime #107) while still telling
     *  the core codec which scale it is. Additive → nullable. */
    val scaleName: String? = null,
    /** Remembered dose scale (#665): a second scale beside the grinder whose
     *  steady weight fills Brew's dose. Its address and advertised name, the
     *  cup scale's rule; never the cup scale's device. */
    val doseScaleAddress: String? = null,
    val doseScaleName: String? = null,
    /** "Fill Brew's dose" on the Dose card (default on): off, the dose scale
     *  only shows a weight. */
    val doseScaleFillBrew: Boolean = true,
    /** "Tare a dosing cup" (default off): the core tares one it recognises on
     *  the dose scale (#1526). */
    val doseScaleTareCup: Boolean = false,
    /** "Avoid Auto when dosing" (default off): the core switches the dose
     *  scale out of its automatic mode when it connects. */
    val doseScaleAvoidAuto: Boolean = false,
    /** Remembered grinder Bluetooth address and advertised name: the same
     *  per-device auto-connect rule as the scale's (grinder-ble decision 7:
     *  a grinder's identity is stored like a scale's and the DE1's). */
    val grinderAddress: String? = null,
    val grinderName: String? = null,
    /** The remembered milk thermometer (#853): stored like the grinder's. */
    val thermometerAddress: String? = null,
    val thermometerName: String? = null,
    /** The owned grinder record ([coffee.crema.core.Grinder] id) the grinder at
     *  [grinderLinkedAddress] is linked to (SPEC grinder-ble §6.1). Per device,
     *  beside the address it belongs to; not library data. */
    val grinderLinkedAddress: String? = null,
    val grinderLinkedId: String? = null,
    // ── Multi-device LAN proxy: hub and remotes ──────────────────────────────
    /** Proxy role — `"normal" | "primary" | "secondary"` (users see normal,
     *  hub, remote). `normal` = today's single-device behaviour. Set live by the
     *  Hub mode switch and "Connect through"; the device restarts in it. */
    val proxyRole: String = "normal",
    /** The hub a remote connects through: its host — an IP, or `10.0.2.2` to
     *  reach an `adb forward`ed port on the dev host from an emulator. Also the
     *  picker's manual hub in every role. */
    val proxyPrimaryHost: String = "",
    /** The hub's relay port (see [proxyPrimaryHost]). */
    val proxyPrimaryPort: Int = 0,
    /** Debug/emulator only: when a `primary` starts, **replay the newest captured
     *  shot as a fake DE1** instead of using live Bluetooth. Default OFF — a real
     *  primary always uses the radio. This must be opt-in: otherwise a primary's
     *  own session recordings (in `captures/`) get auto-replayed on the next launch,
     *  hijacking it into a fake DE1 + blocking the real DE1/scale. Set it in
     *  `prefs.json` for an emulator with no Bluetooth. */
    val replayPrimary: Boolean = false,
    // ── Companion-device association (Android CDM, optional per device) ──────
    /** The remembered DE1's companion association id, or null when it has none.
     *  [COMPANION_ID_UNKNOWN] = associated on API 31–32, where the platform keeps
     *  no id (the address is the key). The system's list stays the source of
     *  truth: a removal in system settings clears this on the next refresh. */
    val de1CompanionId: Int? = null,
    /** The remembered scale's companion association id (same rules). */
    val scaleCompanionId: Int? = null,
    /** Device addresses whose "Reconnect when nearby" offer was declined —
     *  never offered again (Settings still offers it). */
    val companionDeclined: List<String> = emptyList(),
)

/**
 * Resolve the idle-sleep setting on load. A stored value wins. A settings file
 * from before the idle timer migrates the old screensaver coupling, but only a
 * value the user chose: a saver changed from its old 30 min default to N, with
 * "Sleep machine with screensaver" on, becomes an idle sleep of N, snapped to
 * a choice; everyone else gets the default (30). No file at all (a fresh
 * install) is the default too. [fromSaver] / [defaultMin] are the core's rules
 * (`idleSleepMinutesFromSaver`, `defaultIdleSleepMin`), injectable so the JVM
 * tests run without the native library.
 */
internal fun resolveIdleSleep(
    stored: AppPrefs?,
    fromSaver: (Int, Boolean) -> Int = { saver, on -> coffee.crema.core.idleSleepMinutesFromSaver(saver, on).toInt() },
    defaultMin: () -> Int = { coffee.crema.core.defaultIdleSleepMin().toInt() },
): AppPrefs = when {
    stored == null -> AppPrefs(idleSleepMin = defaultMin())
    stored.idleSleepMin != null -> stored
    // The old saver default was 30 for everyone.
    else -> stored.copy(idleSleepMin = fromSaver(stored.screensaverAfterMin ?: 30, stored.sleepMachineWithSaver))
}

/** X41 defaults (owner, 2026-12-09): a tablet shows its saver after 30 min,
 *  a phone has none. */
fun defaultScreensaverAfterMin(isTablet: Boolean): Int = if (isTablet) 30 else 0

/** X41 defaults (owner, 2026-12-09): a tablet holds the screen until its saver
 *  starts; a phone leaves it to the device setting. 30 min is the time offered
 *  on switching to a duration. */
fun defaultKeepScreenAwake(isTablet: Boolean): coffee.crema.core.KeepScreenAwake = coffee.crema.core.KeepScreenAwake(
    mode = if (isTablet) coffee.crema.core.KeepAwakeMode.UntilSaver else coffee.crema.core.KeepAwakeMode.Device,
    minutes = 30u,
)

/** A companion association that exists but has no platform id (API 31–32). */
const val COMPANION_ID_UNKNOWN = -1

/** Map the portable subset of [AppPrefs] → the shared cross-shell [CommonSettings].
 *  Android's field names + chart-channel vocabulary ARE the canonical shape, so
 *  this is a near-identity projection (the web shell does the renaming). */
fun AppPrefs.toCommonSettings(): CommonSettings = CommonSettings(
    themeMode = themeMode,
    maxShotDurationS = maxShotDurationS,
    autoTare = autoTare,
    stopOnWeight = stopOnWeight,
    volumeStopWithScale = volumeStopWithScale,
    // Unset when off, like a setting never chosen.
    flowEstimateStop = flowEstimateStop.takeIf { it },
    waterAfterShot = waterAfterShot.takeIf { it },
    steamFromMilk = steamFromMilk.takeIf { !it },
    steamLearnFromStops = steamLearnFromStops.takeIf { it },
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
    chartChannels = chartChannels.toList(),
    keepScreenOnBrew = keepScreenOnBrew,
    brewCueSound = brewCueSound,
    brewCueHaptics = brewCueHaptics,
    grindAutoSave = grindAutoSave,
    // Unset when off, like a setting never chosen.
    grinderInDevices = grinderInDevices.takeIf { it },
    // Unset when on (the default), like a setting never chosen.
    grinderApplySettings = grinderApplySettings.takeIf { !it },
    scaleButtons = scaleButtons,
    scaleTimerModes = scaleTimerModes.takeIf { it.isNotEmpty() },
    scaleOffOnSleep = scaleOffOnSleep.takeIf { it },
    doseScaleOffOnSleep = doseScaleOffOnSleep.takeIf { it },
    showButtonFeedback = showButtonFeedback,
    // Unset when on, like a setting never chosen.
    smoothPressure = smoothPressure?.takeIf { !it },
    graphBehind = graphBehind?.takeIf { it != GraphBehind.Off },
    showDebugPanel = showDebugPanel,
    defaultDoseG = defaultDoseG,
    defaultRatio = defaultRatio,
    defaultBrewTempC = defaultBrewTempC,
    defaultPreinfuseS = defaultPreinfuseS,
    grinderModel = grinderModel,
    baristaName = baristaName.trim().ifEmpty { null },
    idleSleepMin = idleSleepMin?.toUInt(),
    machineSchedule = machineSchedule,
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
    webhookEnabled = webhookEnabled,
    webhookUrl = webhookUrl,
    webhookEvents = webhookEvents,
)

/** Overlay a restored [CommonSettings] onto these prefs, keeping the platform
 *  extras (BLE/proxy/qcGrind/activeProfileId) untouched. The settings go
 *  through the core's sanitize first ([sanitizeCommonSettings]), which also
 *  resolves the "unset reads as" fields, so none are defaulted here. */
fun AppPrefs.withCommonSettings(cIn: CommonSettings): AppPrefs = sanitizeCommonSettings(cIn).let { c -> copy(
    themeMode = c.themeMode,
    maxShotDurationS = c.maxShotDurationS,
    autoTare = c.autoTare,
    stopOnWeight = c.stopOnWeight,
    volumeStopWithScale = c.volumeStopWithScale!!,
    flowEstimateStop = c.flowEstimateStop == true,
    waterAfterShot = c.waterAfterShot == true,
    steamFromMilk = c.steamFromMilk != false,
    steamLearnFromStops = c.steamLearnFromStops == true,
    requireScale = c.requireScale!!,
    steamEco = c.steamEco,
    steamTwoTap = c.steamTwoTap!!,
    fanThresholdC = c.fanThresholdC!!,
    usbChargingMode = c.usbChargingMode!!,
    preFlush = c.preFlush,
    steamPurge = c.steamPurge,
    weightUnit = c.weightUnit,
    tempUnit = c.tempUnit,
    pressureUnit = c.pressureUnit,
    volumeUnit = c.volumeUnit,
    waterLevelUnit = c.waterLevelUnit!!,
    waterWarnMl = c.waterWarnMl,
    waterRefillPointMm = c.waterRefillPointMm,
    chartChannels = c.chartChannels.toSet(),
    keepScreenOnBrew = c.keepScreenOnBrew,
    brewCueSound = c.brewCueSound,
    brewCueHaptics = c.brewCueHaptics,
    grindAutoSave = c.grindAutoSave,
    grinderInDevices = c.grinderInDevices == true,
    grinderApplySettings = c.grinderApplySettings != false,
    scaleButtons = c.scaleButtons,
    scaleTimerModes = c.scaleTimerModes.orEmpty(),
    scaleOffOnSleep = c.scaleOffOnSleep == true,
    doseScaleOffOnSleep = c.doseScaleOffOnSleep == true,
    showButtonFeedback = c.showButtonFeedback,
    smoothPressure = c.smoothPressure,
    graphBehind = c.graphBehind,
    showDebugPanel = c.showDebugPanel,
    defaultDoseG = c.defaultDoseG,
    defaultRatio = c.defaultRatio,
    defaultBrewTempC = c.defaultBrewTempC,
    defaultPreinfuseS = c.defaultPreinfuseS,
    grinderModel = c.grinderModel,
    baristaName = c.baristaName.orEmpty(),
    // A backup from before the idle timer carries none: keep this device's.
    idleSleepMin = c.idleSleepMin?.toInt() ?: idleSleepMin,
    machineSchedule = c.machineSchedule,
    qcSteamTimeS = c.qcSteamTimeS,
    qcSteamFlowMlS = c.qcSteamFlowMlS,
    qcSteamTempC = c.qcSteamTempC,
    qcHotWaterTempC = c.qcHotWaterTempC,
    qcHotWaterVolumeMl = c.qcHotWaterVolumeMl,
    qcHotWaterMode = c.qcHotWaterMode,
    qcHotWaterTimeS = c.qcHotWaterTimeS,
    qcHotWaterTimeNoLimit = c.qcHotWaterTimeNoLimit,
    qcHotWaterRatio = c.qcHotWaterRatio,
    qcFlushTimeS = c.qcFlushTimeS,
    qcFlushTempC = c.qcFlushTempC,
    webhookEnabled = c.webhookEnabled!!,
    webhookUrl = c.webhookUrl!!,
    webhookEvents = c.webhookEvents!!,
) }

/** These prefs' stored hot-water fields, for the core's migration rule.
 *  [volumeKnown] false = no `prefs.json` at all: no volume is passed. */
fun AppPrefs.storedHotWater(volumeKnown: Boolean = true): StoredHotWater = StoredHotWater(
    mode = qcHotWaterMode,
    volumeMl = qcHotWaterVolumeMl.takeIf { volumeKnown },
    timeS = qcHotWaterTimeS,
    timeNoLimit = qcHotWaterTimeNoLimit,
    ratio = qcHotWaterRatio,
)

/**
 * The hot-water dose these prefs hold — the core's rule
 * (`initial_hot_water_dose`): a stored mode wins; with none, the [marker]
 * (the device-local copy) when given; else never-changed (no volume, or the
 * old 150 ml default) gives ratio 1:3, a 0 ml volume time mode, and any other
 * volume volume mode.
 */
fun AppPrefs.hotWaterDose(marker: StoredHotWater? = null, volumeKnown: Boolean = true): HotWaterDose =
    prefsJson.decodeFromString(
        HotWaterDose.serializer(),
        initialHotWaterDose(
            prefsJson.encodeToString(StoredHotWater.serializer(), storedHotWater(volumeKnown)),
            marker?.takeIf { qcHotWaterMode == null }?.let { prefsJson.encodeToString(StoredHotWater.serializer(), it) },
        ),
    )

/** These prefs holding [dose], its mode stored. */
fun AppPrefs.withHotWaterDose(dose: HotWaterDose): AppPrefs = copy(
    qcHotWaterMode = dose.mode,
    qcHotWaterTimeS = dose.timeS,
    qcHotWaterTimeNoLimit = dose.timeNoLimit,
    qcHotWaterVolumeMl = dose.volumeMl,
    qcHotWaterRatio = dose.ratio,
)

/** Encodes and decodes the core's hot-water JSON. */
private val prefsJson = Json { ignoreUnknownKeys = true; encodeDefaults = true }

/**
 * Resolve the hot-water dose on load: prefs with a stored mode are kept; any
 * others get the core's answer (see [hotWaterDose]), read through the
 * downgrade [marker] — `hot-water.json`, a copy an older build never rewrites,
 * so a deliberate volume-mode 150 ml survives a downgrade and upgrade. No
 * `prefs.json` at all ([fileExisted] false) passes no volume.
 */
internal fun resolveHotWater(prefs: AppPrefs, fileExisted: Boolean, marker: StoredHotWater?): AppPrefs =
    if (prefs.qcHotWaterMode != null) prefs else prefs.withHotWaterDose(prefs.hotWaterDose(marker, volumeKnown = fileExisted))

/**
 * The on-disk shape of [AppPrefs] (`prefs.json`) — the shared cross-shell
 * [CommonSettings] block plus this device's platform extras alongside it. "Storage
 * IS the shared shape": both shells persist `common` identically, and a backup's
 * settings line reuses it. Pre-unification files were a FLAT [AppPrefs]; [SettingsStore]
 * detects the absence of `common` and migrates them forward.
 */
@Serializable
private data class PersistedPrefs(
    val common: CommonSettings,
    // ── Platform extras (per-device / Android-only; never cross-shell) ────────
    val screensaverAfterMin: Int? = null,
    /** "Keep screen awake" (X41); null = the form-factor default. */
    val keepScreenAwake: coffee.crema.core.KeepScreenAwake? = null,
    val sleepMachineWithSaver: Boolean = true,
    val wakeMachineWithSaver: Boolean = true,
    val sleepOnQuit: Boolean = true,
    val keepConnectedScreenOff: Boolean? = null,
    val autoDriveBackup: Boolean = true,
    val driveBackupWeekly: Boolean = false,
    val driveBackupWifiOnly: Boolean = true,
    /** Absent in a file from before the setting: that install keeps today's 10. */
    val bleSessionsKeep: Int? = null,
    val autoUpdateCheck: Boolean = false,
    val lastUpdateCheckAtMs: Long? = null,
    val lastSeenLatestVersion: String? = null,
    val lastBrewLogMethod: String? = null,
    @Serializable(with = coffee.crema.beans.GrindTextSerializer::class)
    val qcGrind: String? = null,
    val activeProfileId: String? = null,
    val profileCleared: Boolean = false,
    val activeRecipeId: String? = null,
    val de1Address: String? = null,
    val scaleAddress: String? = null,
    val scaleName: String? = null,
    val doseScaleAddress: String? = null,
    val doseScaleName: String? = null,
    val doseScaleFillBrew: Boolean = true,
    val doseScaleTareCup: Boolean = false,
    val doseScaleAvoidAuto: Boolean = false,
    val grinderAddress: String? = null,
    val grinderName: String? = null,
    val thermometerAddress: String? = null,
    val thermometerName: String? = null,
    val grinderLinkedAddress: String? = null,
    val grinderLinkedId: String? = null,
    val proxyRole: String = "normal",
    val proxyPrimaryHost: String = "",
    val proxyPrimaryPort: Int = 0,
    val replayPrimary: Boolean = false,
    val de1CompanionId: Int? = null,
    val scaleCompanionId: Int? = null,
    val companionDeclined: List<String> = emptyList(),
    val scaleButtonsNudged: List<String> = emptyList(),
    /** The mains pin (#651): 0 = Auto. Per device. */
    val lineFrequencyOverride: Float = 0f,
)

private fun AppPrefs.toPersisted(): PersistedPrefs = PersistedPrefs(
    common = toCommonSettings(),
    screensaverAfterMin = screensaverAfterMin,
    keepScreenAwake = keepScreenAwake,
    sleepMachineWithSaver = sleepMachineWithSaver,
    wakeMachineWithSaver = wakeMachineWithSaver,
    sleepOnQuit = sleepOnQuit,
    keepConnectedScreenOff = keepConnectedScreenOff,
    autoDriveBackup = autoDriveBackup,
    driveBackupWeekly = driveBackupWeekly,
    driveBackupWifiOnly = driveBackupWifiOnly,
    bleSessionsKeep = bleSessionsKeep,
    autoUpdateCheck = autoUpdateCheck,
    lastUpdateCheckAtMs = lastUpdateCheckAtMs,
    lastSeenLatestVersion = lastSeenLatestVersion,
    lastBrewLogMethod = lastBrewLogMethod,
    qcGrind = qcGrind,
    activeProfileId = activeProfileId,
    profileCleared = profileCleared,
    activeRecipeId = activeRecipeId,
    de1Address = de1Address,
    scaleAddress = scaleAddress,
    scaleName = scaleName,
    doseScaleAddress = doseScaleAddress,
    doseScaleName = doseScaleName,
    doseScaleFillBrew = doseScaleFillBrew,
    doseScaleTareCup = doseScaleTareCup,
    doseScaleAvoidAuto = doseScaleAvoidAuto,
    grinderAddress = grinderAddress,
    grinderName = grinderName,
    thermometerAddress = thermometerAddress,
    thermometerName = thermometerName,
    grinderLinkedAddress = grinderLinkedAddress,
    grinderLinkedId = grinderLinkedId,
    proxyRole = proxyRole,
    proxyPrimaryHost = proxyPrimaryHost,
    proxyPrimaryPort = proxyPrimaryPort,
    replayPrimary = replayPrimary,
    de1CompanionId = de1CompanionId,
    scaleCompanionId = scaleCompanionId,
    companionDeclined = companionDeclined,
    scaleButtonsNudged = scaleButtonsNudged,
    lineFrequencyOverride = lineFrequencyOverride,
)

private fun PersistedPrefs.toAppPrefs(): AppPrefs = AppPrefs().withCommonSettings(common).copy(
    screensaverAfterMin = screensaverAfterMin,
    keepScreenAwake = keepScreenAwake,
    sleepMachineWithSaver = sleepMachineWithSaver,
    wakeMachineWithSaver = wakeMachineWithSaver,
    sleepOnQuit = sleepOnQuit,
    keepConnectedScreenOff = keepConnectedScreenOff,
    autoDriveBackup = autoDriveBackup,
    driveBackupWeekly = driveBackupWeekly,
    driveBackupWifiOnly = driveBackupWifiOnly,
    bleSessionsKeep = bleSessionsKeep ?: coffee.crema.ble.BleSessionRecorder.EXISTING_SESSIONS_KEEP,
    autoUpdateCheck = autoUpdateCheck,
    lastUpdateCheckAtMs = lastUpdateCheckAtMs,
    lastSeenLatestVersion = lastSeenLatestVersion,
    lastBrewLogMethod = lastBrewLogMethod,
    qcGrind = qcGrind,
    activeProfileId = activeProfileId,
    profileCleared = profileCleared,
    activeRecipeId = activeRecipeId,
    de1Address = de1Address,
    scaleAddress = scaleAddress,
    scaleName = scaleName,
    doseScaleAddress = doseScaleAddress,
    doseScaleName = doseScaleName,
    doseScaleFillBrew = doseScaleFillBrew,
    doseScaleTareCup = doseScaleTareCup,
    doseScaleAvoidAuto = doseScaleAvoidAuto,
    grinderAddress = grinderAddress,
    grinderName = grinderName,
    thermometerAddress = thermometerAddress,
    thermometerName = thermometerName,
    grinderLinkedAddress = grinderLinkedAddress,
    grinderLinkedId = grinderLinkedId,
    proxyRole = proxyRole,
    proxyPrimaryHost = proxyPrimaryHost,
    proxyPrimaryPort = proxyPrimaryPort,
    replayPrimary = replayPrimary,
    de1CompanionId = de1CompanionId,
    scaleCompanionId = scaleCompanionId,
    companionDeclined = companionDeclined,
    scaleButtonsNudged = scaleButtonsNudged,
    lineFrequencyOverride = lineFrequencyOverride,
)

/**
 * The **single-owner session config** a primary pushes to its mirrors
 * (multi-device M2 T2) — a config-only subset of [AppPrefs] plus the live
 * `activeBeanId`. It deliberately EXCLUDES per-device identity
 * (`de1Address`/`scaleAddress`) and UI-only prefs (theme, keep-screen-on, debug
 * panel, chart channels): a secondary snaps its active profile/bean, SAW, QC and
 * units to the primary on attach, but keeps its own device bindings and look.
 * Ferried as JSON inside a `Frame.Config`. All fields default so an older mirror
 * decodes a newer primary's snapshot cleanly.
 */
@Serializable
data class ConfigSnapshot(
    val activeProfileId: String? = null,
    /** The active profile's full wire JSON, sent **only for a custom profile** the
     *  mirror might lack (built-ins are present on every install, covered by the id).
     *  A secondary shows it as a transient display overlay so the curve/targets/name
     *  match the primary even for a profile it never saved — see
     *  `MainViewModel.mirroredProfile`. Null ⟺ the active profile is a built-in. */
    val activeProfileJson: String? = null,
    val activeBeanId: String? = null,
    /** A one-line summary (roaster · name · freshness) of the active bean, so the
     *  mirror's bean chip renders even when that bean isn't in its own library.
     *  Full bean sync is out of scope — this is display only. */
    val activeBeanSummary: String? = null,
    /** The active bag is empty on the hub, for a remote's Brew banner (#302). A
     *  remote holds no live copy of the hub's stock. Display only. */
    val activeBagEmpty: Boolean = false,
    /** The hub's active bag's name and its saved grind row for the hub's
     *  active grinder (the "no grinder" slot with none), #488 S8: a remote's
     *  libraries aren't synced, so its unsaved-grind marker and Quick Save
     *  read these, not its own copy of the bag. Null = no bag / none saved. */
    val activeBagName: String? = null,
    /** That bag's roaster: with the name, which coffee it is (the shot behind a
     *  remote's graph). Null = none, or an older hub. */
    val activeBagRoaster: String? = null,
    val activeBagGrind: coffee.crema.core.BagGrind? = null,
    /** The hub's active grinder (#488): its id (a pointer into the hub's own
     *  library, review F3), and its name and scale so a remote shows the hub's
     *  grind range and unit without the record. Display only; null = none. */
    val activeGrinderId: String? = null,
    val activeGrinderName: String? = null,
    val activeGrinderScale: coffee.crema.core.GrindScale? = null,
    val stopOnWeight: Boolean = false,
    val autoTare: Boolean = false,
    val maxShotDurationS: Float = 45f,
    val qcSteamTimeS: Float = 12f,
    val qcSteamFlowMlS: Float = 1.2f,
    val qcSteamTempC: Float = 148f,
    val qcHotWaterTempC: Float = 80f,
    val qcHotWaterVolumeMl: Float = 150f,
    val qcFlushTimeS: Float = 4f,
    val qcFlushTempC: Float = 95f,
    /** The hub's Brew grind as text (#488 round 2); an older hub's number reads as its digits. */
    @Serializable(with = coffee.crema.beans.GrindTextSerializer::class)
    val qcGrind: String? = null,
    /** The hub's hot-water dose (A22–A25), beside [qcHotWaterVolumeMl]. Null
     *  = not carried: the rows read "Waiting for <hub>". */
    val qcHotWaterMode: coffee.crema.core.HotWaterMode? = null,
    val qcHotWaterTimeS: Float? = null,
    val qcHotWaterTimeNoLimit: Boolean? = null,
    val qcHotWaterRatio: Float? = null,
    /** The hub core's resolved hot-water target, so a remote shows the hub's
     *  own number without recomputing it. Null until the hub has one. */
    val hotWaterTarget: coffee.crema.core.HotWaterTarget? = null,
    /** The hub core's time to ready (#671), so a remote's phone card shows
     *  the hub's estimate (its own read-only core never runs the tracker).
     *  Null until the hub has one, and from an older hub. Display only. */
    val timeToReady: coffee.crema.core.TimeToReadyView? = null,
    /** The hub core's weight estimate model (#747): a remote's estimate and
     *  its Settings row use the hub's learned retention, not the default.
     *  Null from an older hub (the remote keeps the default). */
    val retention: coffee.crema.core.RetentionView? = null,
    /** The hub's shot, or else its next one, runs behind the first-step guard:
     *  the DE1's frames are then one above the profile's steps, and only the
     *  core that uploaded the profile knows. Null from an older hub = no. */
    val firstStepGuard: Boolean? = null,
    /** The hub's cup (#663): this cup's changes and the next cup they
     *  resolve to, with each value's source. A remote shows the resolved cup
     *  and lays its unanswered edits over the changes. Null from a hub that
     *  hasn't resolved a cup yet. */
    val cup: coffee.crema.core.HubCup? = null,
    /** The primary's display name (its device label), so a mirror's authority cue
     *  can read "Mirroring <primary>" instead of a bare "Mirroring" (issue 10). */
    val primaryName: String = "",
    /** Config owner — always `"primary"` from a primary; a secondary uses it to
     *  flag that it is viewing as a read-only mirror. */
    val authority: String = "primary",
    // ── Settings ownership (spec §6.1). Every v4 hub sends these, so they are
    // required: a snapshot without one fails to decode and is dropped. ─────
    /** A counter from 0 the hub bumps for every snapshot it builds; a remote
     *  drops one at or below the last it applied, and resets on each Welcome. */
    val rev: Long,
    val steamEco: Boolean,
    val steamTwoTap: Boolean,
    val fanThresholdC: Float,
    /** The resolved refill point (the default when unset), raw sensor mm. */
    val waterRefillPointMm: Float,
    /** The DE1's mains heater voltage (MMR `HeaterVoltage`); null until the
     *  hub has read the register. */
    val heaterVoltage: Int? = null,
    /** The DE1's flow calibration multiplier, decoded; null until read. */
    val flowMultiplier: Float? = null,
    /** The hub core's resolved line frequency, Hz (null until it is known),
     *  and its override (0 = auto). */
    val lineFrequencyHz: Float? = null,
    val lineFrequencyOverride: Float,
    /** The cup-warmer setpoint (Bengle, MMR `CupWarmerTemp`); null on other machines. */
    val cupWarmerTempC: Int? = null,
    val volumeStopWithScale: Boolean,
    val requireScale: Boolean,
    val preFlush: Boolean,
    val steamPurge: Boolean,
    val idleSleepMin: Int,
    /** The hub's connected grinder, as a summary (grinder-ble §6.2): a remote
     *  shows it, never connects it. Absent when the hub has no grinder
     *  connected or linked, and from a hub before G3b. */
    val grinder: GrinderSnapshot? = null,
    /** The hub core's dose follow (#667): what Brew's dose card shows, from
     *  its dose scale. A remote shows it and never runs dose follow itself.
     *  Null from a hub without one. Also sent on its own in a
     *  `DoseFollowUpdate`. */
    val doseFollow: coffee.crema.core.DoseFollowView? = null,
    /** The hub's milk probe (#853, alpha): what its core shows, for display.
     *  A remote never stops a steam itself. Null from a hub that has seen no
     *  probe. Also sent on its own in a [MilkProbeUpdate]. */
    val milkProbe: coffee.crema.core.MilkProbeView? = null,
    /** The containers on the hub's scales (#677), for display: a remote's own
     *  core has none. Null from an older hub. Also sent on its own in a
     *  [VesselsUpdate]. */
    val vessels: VesselsSnapshot? = null,
    /** The hub's steam from milk weight (#848), for display: its core sets the
     *  time. Null from a hub without one. */
    val steamMilk: SteamMilkSnapshot? = null,
    /** The hub's dose scale (#667): its link and name; null = none. */
    val doseScale: DoseScaleSnapshot? = null,
    /** Display-only hub Brew scale identity and connection, independent of a remote's attachment. */
    val brewScale: DoseScaleSnapshot? = null,
    /** The hub's machine schedule (#678): a paired remote shows it read-only,
     *  "Set on ‹hub›", and never arms one of its own. Absent from a hub before
     *  #678, and then unknown on the remote, never "Off". */
    val machineSchedule: coffee.crema.core.MachineSchedule? = null,
    // ── The hub's recipes (#859, recipes-unified §7.1): the core's
    // `recipe_relay_fields`, embedded as they are. Kept as JSON so a value
    // from a newer hub can't fail the whole snapshot: a remote reads them
    // with the core's `recipe_relay_read`, never with a serializer. ─────────
    /** The hub's pinned and recent recipes that need the DE1. Null from a hub
     *  before #859, which doesn't know `setActiveRecipe` either. */
    val recipeMenu: JsonElement? = null,
    /** The hub's run, armed or in progress. */
    val recipeRun: JsonElement? = null,
    /** The last run that closed, until the next one does. */
    val lastRun: JsonElement? = null,
    /** Why the hub refuses every pick now. */
    val pickLock: JsonElement? = null,
    /** The recipe the hub's Save writes to now (#1390). */
    val recipeSave: JsonElement? = null,
    /** The hot water pouring on the hub, a `WaterPourView`; null when none pours, or from an older hub. */
    val waterPour: JsonElement? = null,
    /** Whether the hub's DE1 starts from the app (#860): a remote's own
     *  read-only core never says, and the hub takes its machine starts only
     *  when it does. Null from an older hub, which takes none. */
    val startPolicy: coffee.crema.core.StartPolicy? = null,
    /** This hub takes a remote's taps on its run (#860). An older hub that
     *  sends its run takes none: its remotes show it with nothing to tap. */
    val recipeTaps: Boolean? = null,
    /** This hub takes a remote's `setSteamStep` (#1207). From an older hub,
     *  a remote's Steam card shows the step and changes nothing. */
    val steamStepTaps: Boolean? = null,
    /** The hub's containers, for a remote's picker (#677). Null from an older
     *  hub, which doesn't take `pickContainer` either. */
    val containers: List<coffee.crema.core.Container>? = null,
)

/**
 * The hub's connected grinder in its config snapshot (grinder-ble §6.2):
 * summaries only, never its raw GATT, and never its serial, Wi-Fi name or
 * Bluetooth address. A remote shows "480 μm · from Motto 80 on ‹hub›" and,
 * while [follow] is `Following`, refuses its own grind dial with the hub's
 * words (owner decision 5).
 */
@Serializable
data class GrinderSnapshot(
    /** A grinder is linked to the hub now (its readings arriving). */
    val connected: Boolean = false,
    /** The model, for display ("Motto 80"). */
    val model: String? = null,
    /** What it is doing (`GrinderState`: "Idle", "Grinding", …). */
    val state: String? = null,
    /** Follow mode on the hub (`FollowStatus`: "Following", "Paused", …). */
    val follow: String? = null,
    /** The dial: the steady value while following, else the latest reading. */
    val setting: String? = null,
    /** Grinding speed, rpm. */
    val grindRpm: Int? = null,
    /** Bean-feeder speed, rpm. */
    val feedRpm: Int? = null,
    /** The hub's grinder record it is linked to, and that record's name. */
    val grinderId: String? = null,
    val grinderName: String? = null,
    /** The last grind on the hub: how long it ran, ms, and at what setting. */
    val lastGrindMs: Int? = null,
    val lastGrindSetting: String? = null,
)

/**
 * The hub's grinder block on its own, in a `Frame.Grinder` (grinder-ble
 * §6.2): what a turning collar changes, without the rest of the snapshot.
 * [rev] comes from the same counter as [ConfigSnapshot.rev], so a remote
 * keeps whichever of the two carried the newer block. [grinder] null = the
 * hub has no grinder connected or linked now.
 */
@Serializable
data class GrinderUpdate(
    val rev: Long,
    val grinder: GrinderSnapshot? = null,
)

/** The hub's steam from milk weight in a snapshot (#848): the core's view,
 *  without what only the hub can do. */
@Serializable
data class SteamMilkSnapshot(
    val view: coffee.crema.core.SteamMilkView,
    /** The jug's name: a remote's own containers aren't the hub's. */
    val jug: String? = null,
    /** When the steam time was set, the hub's wall clock, Unix ms. */
    val appliedAtWallMs: Long? = null,
)

/** The hub's dose scale in a snapshot (#667): whether it is connected now,
 *  and its model. */
@Serializable
data class DoseScaleSnapshot(
    val connected: Boolean = false,
    val name: String? = null,
    /** Suffix only; never a full Bluetooth address. */
    val shortId: String? = null,
)

/**
 * The hub's dose follow on its own, in a `Frame.DoseFollow` (#667): a live
 * dose weight without the rest of the snapshot. [rev] comes from the same
 * counter as [ConfigSnapshot.rev], so a remote keeps whichever of the two
 * carried the newer view.
 */
@Serializable
data class DoseFollowUpdate(
    val rev: Long,
    val doseFollow: coffee.crema.core.DoseFollowView? = null,
    val doseScale: DoseScaleSnapshot? = null,
)

/**
 * The hub's milk probe on its own, in a `Frame.MilkProbe` (#853): a warming
 * jug without the rest of the snapshot. [rev] comes from the same counter as
 * [ConfigSnapshot.rev], so a remote keeps whichever of the two is newer.
 */
@Serializable
data class MilkProbeUpdate(
    val rev: Long,
    val milkProbe: coffee.crema.core.MilkProbeView? = null,
)

/** The container on each of the hub's scales (#677), as its core relays it;
 *  null with nothing to say of that scale. */
@Serializable
data class VesselsSnapshot(
    val cup: coffee.crema.core.RelayedVessel? = null,
    val dose: coffee.crema.core.RelayedVessel? = null,
)

/**
 * The containers on the hub's scales on their own, in a `Frame.Vessels`
 * (#677). [rev] comes from the same counter as [ConfigSnapshot.rev], so a
 * remote keeps whichever of the two is newer.
 */
@Serializable
data class VesselsUpdate(
    val rev: Long,
    val vessels: VesselsSnapshot? = null,
)

/** Webhook keys a web backup from before #661 kept beside `common`. */
private val MOVED_WEBHOOK_KEYS = listOf("webhookEnabled", "webhookUrl", "webhookEvents")

/**
 * A stored settings line's `common`, with the settings that were kept beside it
 * up to v0.13.0 and are shared now: "Show in Devices and the rail" (both apps),
 * web's "Smooth pressure curve" (#630) and web's webhooks (#661, which a restore
 * still holds for the user's OK). `common`'s own value wins. The upgrade
 * ([decodePrefs]) and a restore both read a line through here; web's is
 * `withLegacyPlatformKeys`. Null when the line has no `common`.
 */
internal fun commonWithMovedKeys(line: JsonObject): JsonObject? {
    val common = line["common"] as? JsonObject ?: return null
    fun missing(key: String) = common[key] == null || common[key] is JsonNull
    fun flag(key: String) = (line[key] as? JsonPrimitive)?.takeUnless { it.isString }?.booleanOrNull
    val moved = buildMap<String, JsonElement> {
        // Only the value that isn't the default: unset already reads as it.
        if (missing("grinderInDevices") && flag("grinderInDevices") == true) put("grinderInDevices", JsonPrimitive(true))
        if (missing("smoothPressure") && flag("smoothPressure") == false) put("smoothPressure", JsonPrimitive(false))
        for (key in MOVED_WEBHOOK_KEYS) if (missing(key)) line[key]?.takeIf { it !is JsonNull }?.let { put(key, it) }
    }
    return if (moved.isEmpty()) common else JsonObject(common + moved)
}

/** Decode `prefs.json`'s text: the nested shape, or a pre-unification FLAT
 *  [AppPrefs] (decoded directly; the next save rewrites it nested). */
internal fun decodePrefs(json: Json, text: String): AppPrefs {
    val raw = json.parseToJsonElement(text).jsonObject
    // An old, unknown or wrong-typed display choice must not make otherwise
    // valid prefs unreadable: it reads as unset (the form-factor default).
    val keepAwake = raw["keepScreenAwake"]?.let { runCatching { json.decodeFromJsonElement(coffee.crema.core.KeepScreenAwake.serializer(), it) }.getOrNull() }
        ?.takeIf { it.minutes in 1u..Int.MAX_VALUE.toUInt() }
    val saver = (raw["screensaverAfterMin"] as? JsonPrimitive)?.takeUnless { it.isString }?.intOrNull?.takeIf { it >= 0 }
    val obj = JsonObject(
        raw - "screenOffAfterMin" +
            ("keepScreenAwake" to (keepAwake?.let { json.encodeToJsonElement(coffee.crema.core.KeepScreenAwake.serializer(), it) } ?: JsonNull)) +
            ("screensaverAfterMin" to (saver?.let(::JsonPrimitive) ?: JsonNull)),
    )
    val common = commonWithMovedKeys(obj) ?: obj["common"] ?: return decodeFlatPrefs(json, obj)
    // The core's sanitize first, so one wrong-typed or out-of-range field
    // can't make the whole file unreadable.
    val clean = JsonObject(obj + ("common" to json.encodeToJsonElement(CommonSettings.serializer(), sanitizeCommonSettings(common))))
    return json.decodeFromJsonElement(PersistedPrefs.serializer(), clean).toAppPrefs()
}

/** A pre-unification FLAT `prefs.json`: its shared fields (Android's names
 *  are the canonical ones) go through the core's sanitize, the rest decode as
 *  before, so an old file with one bad value still loads. */
private fun decodeFlatPrefs(json: Json, obj: JsonObject): AppPrefs {
    val commonKeys = CommonSettings.serializer().descriptor.elementNames.toSet()
    val platform = JsonObject(obj.filterKeys { it !in commonKeys })
    return json.decodeFromJsonElement(AppPrefs.serializer(), platform).withCommonSettings(sanitizeCommonSettings(obj))
}

/** File-backed JSON persistence for [AppPrefs] (`filesDir/prefs.json`). */
class SettingsStore(private val context: Context, private val json: Json) {
    private val file get() = File(context.filesDir, FILE_NAME)

    /** One save at a time, and never an older snapshot after a newer one. */
    private val saveLock = Mutex()
    private var lastGeneration = Long.MIN_VALUE

    suspend fun load(): AppPrefs = withContext(Dispatchers.IO) {
        val stored = when (val outcome = loadStore(file, WHAT) { text -> decodePrefs(json, text) }) {
            is SafeLoad.Loaded -> outcome.value
            SafeLoad.Absent, is SafeLoad.Corrupt, is SafeLoad.Unavailable -> null
        }
        val marker = if (stored?.qcHotWaterMode == null) readHotWaterMarker() else null
        val prefs = resolveHotWater(resolveIdleSleep(stored), fileExisted = stored != null, marker = marker)
        // Persist a migration once, so a later screensaver change can't move
        // it, and the hot-water never-changed rule never runs again.
        if (stored != null && (stored.idleSleepMin == null || stored.qcHotWaterMode == null)) save(prefs)
        prefs
    }

    /** The downgrade marker (`hot-water.json`), or null. */
    private fun readHotWaterMarker(): StoredHotWater? =
        when (val outcome = loadStore(markerFile, null) { text -> json.decodeFromString(StoredHotWater.serializer(), text) }) {
            is SafeLoad.Loaded -> outcome.value
            SafeLoad.Absent, is SafeLoad.Corrupt, is SafeLoad.Unavailable -> null
        }

    /**
     * Write [prefs]. Saves run one at a time. A save with a [generation] (the
     * VM numbers each snapshot when it builds it) is skipped when a newer
     * snapshot was already written, so a fire-and-forget save that loses the
     * race can never put older values back (spec §7.5 step 5).
     */
    /** Whether it landed; a snapshot older than one written counts as landed. */
    suspend fun save(prefs: AppPrefs, generation: Long? = null): Boolean {
        if (!SaveFloor.admit(file, WHAT)) return false
        // This lock holds the generation check and both writes together.
        return withContext(NonCancellable + Dispatchers.IO) {
            saveLock.withLock {
                if (generation != null) {
                    if (generation < lastGeneration) return@withLock true
                    lastGeneration = generation
                }
                val saved = saveStore(file, WHAT) { json.encodeToString(PersistedPrefs.serializer(), prefs.toPersisted()) }
                // Every save of a stored dose rewrites the downgrade marker.
                if (prefs.qcHotWaterMode != null) {
                    runCatching { json.encodeToString(StoredHotWater.serializer(), prefs.storedHotWater()) }
                        .onSuccess { saveItem(markerFile, it) }
                }
                // The scheduled wake's alarm follows the prefs as committed
                // (an edit, a pairing, a role change), in save order.
                if (saved) coffee.crema.headless.WakeAlarms.arm(context, coffee.crema.headless.WakeAlarms.Plan.of(prefs))
                saved
            }
        }
    }

    /**
     * Turn off schedule (B1-swipe) in the prefs as committed, before this
     * session loaded them too (B1-4 review 8): the committed file, read and
     * written back with only the schedule's switch off, in save order, and
     * the alarm re-armed from it (the revision moves on, so an alarm already
     * on its way is refused). Not a snapshot of this session's state, so the
     * load floor doesn't hold it back. True when the committed schedule is
     * off now (or there is none).
     */
    suspend fun turnOffSchedule(): Boolean = withContext(NonCancellable + Dispatchers.IO) {
        saveLock.withLock {
            inSaveOrder(file) {
                // Only the file as committed: one read from a backup is left
                // to the load, which keeps the damaged one aside first.
                val read = SafeFile.peek(file) { decodePrefs(json, it) }
                val prefs = (read as? SafeLoad.Loaded)?.takeIf { it.recoveredFrom == null }?.value ?: return@inSaveOrder false
                val schedule = prefs.machineSchedule
                if (schedule == null || !schedule.enabled) return@inSaveOrder true
                val off = prefs.copy(machineSchedule = schedule.copy(enabled = false))
                val saved = runCatching { json.encodeToString(PersistedPrefs.serializer(), off.toPersisted()) }
                    .map { saveItem(file, it) }
                    .getOrDefault(false)
                if (saved) coffee.crema.headless.WakeAlarms.arm(context, coffee.crema.headless.WakeAlarms.Plan.of(off))
                saved
            }
        }
    }

    /** Test seam: returns once every save asked for so far has finished (the
     *  lock is fair, so this waits behind them). A ViewModel's saves can still
     *  be queued when its test ends; the next test's ViewModel starts a new
     *  save session, which would refuse them. */
    internal suspend fun awaitSaves() {
        withContext(NonCancellable + Dispatchers.IO) { saveLock.withLock { } }
    }

    /** Delete the store file and every copy of it (Erase all data; final review 05 N-1). */
    suspend fun erase() {
        // After any save in flight, so an old snapshot can't land after the erase.
        withContext(NonCancellable + Dispatchers.IO) {
            saveLock.withLock {
                eraseStore(file)
                eraseStore(markerFile)
                coffee.crema.headless.WakeAlarms.arm(context, null)
            }
        }
    }

    private val markerFile get() = File(context.filesDir, MARKER_FILE_NAME)

    internal companion object {
        const val FILE_NAME = "prefs.json"
        const val WHAT = "settings"
        const val MARKER_FILE_NAME = "hot-water.json"
    }
}
