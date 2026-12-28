package coffee.crema.ui

import coffee.crema.core.MachineState
import coffee.crema.core.MmrRegister

/*
 * The start policy on Android (#653, #808, #811). Every tap sends its
 * request, as de1app's `start_*` do, and Brew looks the same on every
 * machine: a machine that starts flows only from its group head lights the
 * matching button and waits for the press. The core reports the policy
 * (`StartPolicyChanged`, MainUiState.startPolicy, which Settings shows) and
 * words a slow start itself (`StartHint`, `FlowNotEntered`).
 */

/** A flow the app starts: espresso, steam, hot water or a flush. */
fun MachineState.isAppStartedFlow(): Boolean =
    this == MachineState.Espresso || this == MachineState.Steam ||
        this == MachineState.HotWater || this == MachineState.HotWaterRinse

/**
 * Hot water asked for right after a shot starts at once, though this DE1's flows
 * wait for a press at the group head: firmware 1359 or newer. The core's rule,
 * for the words.
 */
fun MainUiState.waterStartsAfterShot(): Boolean = coffee.crema.core.waterStartsAfterShot(
    de1MachineInfo[MmrRegister.GhcInfo], de1MachineInfo[MmrRegister.FirmwareVersion], de1MachineInfo[MmrRegister.MachineModel],
)
