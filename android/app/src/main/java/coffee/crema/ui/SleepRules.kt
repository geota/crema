package coffee.crema.ui

import coffee.crema.core.MmrRegister
import coffee.crema.core.MachineState

/** Sleep and its GoingToSleep run-up both count as "the machine is down". */
internal fun MachineState?.isAsleep(): Boolean =
    this == MachineState.Sleep || this == MachineState.GoingToSleep

/**
 * Whether an AUTOMATIC sleep request (screensaver coupling, sleep-on-quit)
 * would be latched by the DE1 and fire right after the user refills the tank
 * instead of sleeping the machine now — firmware < 1357 (or unknown) in
 * Refill, or any Bengle in Refill (decaid 7a0b0c28 / f8cd9553). The rule
 * lives in core ([coffee.crema.core.sleepRequestLatchesInRefill]); [latches]
 * is injectable so the wiring is testable on the JVM without the native lib.
 */
internal fun sleepLatchesInRefill(s: MainUiState): Boolean =
    sleepLatchesInRefill(s.machineStateName, s.machineSubstate, s.de1MachineInfo)

/** [sleepLatchesInRefill] over the raw UI fields — the testable seam. */
internal fun sleepLatchesInRefill(
    state: MachineState?,
    substate: String?,
    machineInfo: Map<MmrRegister, UInt>,
    latches: (String, String, UInt?, UInt?) -> Boolean = { st, sub, fw, model ->
        coffee.crema.core.sleepRequestLatchesInRefill(st, sub, fw, model)
    },
): Boolean {
    if (state == null) return false
    return latches(
        state.string,
        substate ?: "",
        machineInfo[MmrRegister.FirmwareVersion],
        machineInfo[MmrRegister.MachineModel],
    )
}
