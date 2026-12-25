package coffee.crema.ui

/**
 * The connected-grinder part of [MainUiState] (#880): the remembered grinder,
 * its link to a grinder record, its live identity, what it was last told to
 * apply and Brew's follow mode, and its two settings. The grinder records
 * themselves are the library's ([MainUiState.grinders]). Read through
 * [MainUiState]'s same-named getters; written as
 * `it.copy(grinderDevice = it.grinderDevice.copy(...))`.
 */
data class GrinderDeviceUi(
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
    /** "Apply bag and recipe settings to the grinder" (persisted, default on, GW3). */
    val grinderApplySettings: Boolean = true,
    /** The last automatic grinder apply as the core words it (Brew's grind
     *  note, with Undo); null when there is none or it was dropped. */
    val grinderApply: coffee.crema.core.GrinderApplyView? = null,
    /** Counts those applies' messages (a recipe's shows once per message). */
    val grinderApplySeq: Long = 0,
    /** The pick that apply was for: the note shows only while Brew still
     *  has it ([hasPick]). */
    val grinderApplyFor: GrinderApplyOwner? = null,
    /** What the connected, linked grinder is set to now (null with none):
     *  Brew's Save plan reads it (#1099 review). */
    val grinderLiveSettings: LinkedGrinderSettings? = null,
    /** Follow mode as the core reports it (`GrinderFollowChanged`): Brew's
     *  grind follows the connected grinder's collar (grinder-ble §5). */
    val grinderFollow: coffee.crema.core.GrinderFollowView = coffee.crema.core.GrinderFollowView(status = coffee.crema.core.FollowStatus.Off),
    /** When follow mode went stale (wall clock, ms), for "last seen 12:03". */
    val grinderFollowStaleSince: Long? = null,
)
