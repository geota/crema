package coffee.crema.ui

/**
 * How the machine and a shot run, the part of [MainUiState] (#880) the user
 * sets: what stops a shot, steam, hot water and flush, sleep, the water tank,
 * and the brew defaults. Saved in [coffee.crema.settings.AppPrefs] by
 * [SettingsController]; on a remote, [effective] lays most of them over from
 * its hub. Read through [MainUiState]'s same-named getters; written as
 * `it.copy(machineSettings = it.machineSettings.copy(...))`.
 */
data class MachineSettingsUi(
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
    /** Opt-in: a recipe's hot water right after its shot starts by itself (#864). */
    val waterAfterShot: Boolean = DefaultPrefs.waterAfterShot,
    /** "Steam from milk weight" and "Learn from my stops" (#848). */
    val steamFromMilk: Boolean = DefaultPrefs.steamFromMilk,
    val steamLearnFromStops: Boolean = DefaultPrefs.steamLearnFromStops,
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
    /** "Sleep after": idle minutes before Crema puts the DE1 to sleep, 0 =
     *  Never. The core's idle-sleep timer owns the decision (see [IdleSleepRunner]);
     *  the same setting on phone, tablet and web (default 30). */
    val idleSleepMin: Int = DEFAULT_IDLE_SLEEP_MIN,
    /** The scheduled wake / sleep (Settings → Machine sleep); null = off. */
    val machineSchedule: coffee.crema.core.MachineSchedule? = null,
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
    /** Max shot duration cap, seconds (persisted in AppPrefs; `0` = none —
     *  the default, the profile dictates shot length). Shown as a Time
     *  stop-condition on Brew + edited in Settings → Brew defaults. */
    val maxShotDurationS: Float = DefaultPrefs.maxShotDurationS,
    /** The DE1's own refill threshold, raw sensor mm — pushed to the machine at
     *  connect. Null = unset → core's 5 mm default. See [refillPointMm]. */
    val waterRefillPointMm: Float? = null,
    /** Low-water warning threshold, canonical ml (#33 follow-up). Null =
     *  unset → [WATER_WARN_DEFAULT_ML]; 0 disables. See [waterWarnThresholdMl]. */
    val waterWarnMl: Float? = null,
)
