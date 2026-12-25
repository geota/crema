package coffee.crema.ui

import coffee.crema.core.EventShotSettingsReadInner
import coffee.crema.core.MmrRegister

/**
 * The DE1 as a device, the part of [MainUiState] (#880) Devices and Settings ›
 * Machine show: the address it reconnects to, its nearby reconnect, and what
 * the machine reports about itself. What it is doing (its state, the shot) and
 * the link's own state stay on [MainUiState]. The reports are
 * [MachineSessionController]'s ([MachineConfigController] re-reads the mains
 * frequency), the addresses follow [ConnectionController], and the nearby
 * reconnect is [PresenceController]'s ([SettingsController] loads the declined).
 * Read through [MainUiState]'s same-named getters; written as
 * `it.copy(de1Device = it.de1Device.copy(...))`.
 */
data class De1DeviceUi(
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
    /** The remembered DE1 address; non-null ⟺ the DE1's "Auto-connect" is ON
     *  (reconnect on drop + connect on launch). Distinct from the LIVE
     *  [de1BluetoothAddress], which is set only while actually connected. */
    val rememberedDe1Address: String? = null,
    /** The DE1 is reconnecting (a remembered device between / during
     *  re-attempts) — the device rows show "Reconnecting…" and "Retry now". */
    val de1Reconnecting: Boolean = false,
    /** The platform supports companion-device association (else the option is hidden). */
    val companionSupported: Boolean = false,
    /** The remembered DE1 has a companion association ("Reconnect when nearby" is on). */
    val de1Companion: Boolean = false,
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
    /** The DE1's temperature and pressure calibration as last read (#631):
     *  the stored `measured` value, in use and factory, per sensor. */
    val de1Calibration: Map<coffee.crema.core.CalTarget, CalibrationValues> = emptyMap(),
    /** The DE1's own steam / hot-water settings (`Event.ShotSettingsRead`) —
     *  the machine's live targets, read at connect and echoed on change. Null
     *  until the first read. Drives the mode chips' target sub-labels and the
     *  steam / hot-water timers (web `ui.de1ShotSettings` parity). */
    val de1ShotSettings: EventShotSettingsReadInner? = null,
    /** The DE1's own refill threshold, RAW sensor mm — reported alongside the level in the
     *  same `Event.WaterLevel` packet as [LiveTelemetry.waterLevelMm] (null before the first report / while
     *  disconnected). The shell defers to this live machine value for the
     *  "refill soon" cue rather than a hardcoded constant, matching the web
     *  shell's `waterRefillThreshold` (issue 29). */
    val waterRefillThresholdMm: Float? = null,
)
