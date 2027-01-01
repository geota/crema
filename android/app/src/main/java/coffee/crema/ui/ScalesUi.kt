package coffee.crema.ui

/**
 * The scales part of [MainUiState] (#880): the cup scale and the dose scale,
 * the remembered cup scale, what the scale's own buttons do, and the settings
 * the connected scale reports. Read through [MainUiState]'s same-named
 * getters; written as `it.copy(scales = it.scales.copy(...))`.
 */
data class ScalesUi(
    /** The remembered scale address; non-null ⟺ the scale's Auto-connect is ON. */
    val rememberedScaleAddress: String? = null,
    /** The remembered scale's advertised name — feeds the scan-free direct
     *  reconnect (codec identify needs the name). */
    val rememberedScaleName: String? = null,
    /** What the scale's own buttons do (persisted, shared): see
     *  [coffee.crema.settings.AppPrefs.scaleButtons]. Empty = the defaults. */
    val scaleButtons: List<coffee.crema.core.ButtonMapEntry> = emptyList(),
    /** The mode a shot switches each kind of scale to (persisted, shared):
     *  see [coffee.crema.settings.AppPrefs.scaleTimerModes]. */
    val scaleTimerModes: List<coffee.crema.core.ScaleTimerMode> = emptyList(),
    /** "Turn the scale off when the DE1 sleeps" (persisted, shared), for the
     *  brew scale and for the dose scale. */
    val scaleOffOnSleep: Boolean = false,
    val doseScaleOffOnSleep: Boolean = false,
    /** "Show what a press did" (persisted, shared); null = never set, read as on. */
    val showButtonFeedback: Boolean? = null,
    /** Scale models whose first unmapped press already offered "Set up"
     *  (persisted, per device). */
    val scaleButtonsNudged: List<String> = emptyList(),
    /** The scale settings the connected scale's weight stream has reported
     *  (Bookoo): a remote knows those values (A16–A18, A21); cleared with
     *  the scale's session. */
    val scaleEchoed: Set<coffee.crema.settings.Setting> = emptySet(),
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
    /** The cup scale's link and identity (#880: grouped, read through
     *  [MainUiState]'s getters, such as [MainUiState.scaleState]). */
    val cupScale: CupScaleUi = CupScaleUi(),
    /** The dose scale beside the grinder (#665). */
    val doseScale: DoseScaleUi = DoseScaleUi(),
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
     * Ultra on firmware 4+ sets flow-rate and ratio mode separately. From
     * 4.0.5 the scale says what they are (`Event.ScaleConfig.auto_stop_for`);
     * before that, this is what Crema set this connection.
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
     * `2` = Auto, `5` = single weight), or `null` until the first `ff12` settings response arrives.
     *
     * Two-way like [scaleAutoStop]: the Bookoo reports its active mode on its
     * `ff12` command channel in the `03 0e` settings response
     * (`Event.ScaleConfig.active_mode`), so the mode selector highlights that
     * live value; it is also updated optimistically the moment the user picks
     * a mode, after which the response confirms it.
     */
    val scaleActiveMode: Int? = null,
    /** How the scale powers on, an id of `ScaleCapabilities.power_on`, or
     *  null until the scale says (`Event.ScaleConfig.power_on`). */
    val scalePowerOn: Int? = null,
    /** The ids of the `ScaleCapabilities.offered_modes` that are on, or null
     *  until the scale says (`Event.ScaleConfig.offered_modes`). */
    val scaleOfferedModes: Set<Int>? = null,
)
