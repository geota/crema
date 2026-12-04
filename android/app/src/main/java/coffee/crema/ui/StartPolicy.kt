package coffee.crema.ui

import coffee.crema.core.MachineState
import coffee.crema.core.PressPrompt
import coffee.crema.core.StartPolicy
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject

/*
 * The start policy on Android (#653): whether the app may start a flow on
 * this DE1, and the "Press … on the group head" prompt drawn where Start was
 * when it may not. The rule is the core's: `de1_domain::start_policy`
 * (de1app's `ghc_required`) decides, the core reports it as
 * `StartPolicyChanged` (MainUiState.startPolicy) and refuses any start it
 * would block; `de1_domain::press_prompt` words the prompt and says whether a
 * press would work now. This file only calls the bridge.
 */

/**
 * The core's prompt for starting [state] under [policy] with the machine as
 * it reports now ([machineState], the raw [substate] name): null under
 * `AppStart` or for a state the app doesn't start; "Checking the machine…"
 * (static, no button) while `Unknown`. A failed core call (never expected) is
 * null.
 */
fun pressPrompt(
    state: MachineState,
    policy: StartPolicy,
    machineState: MachineState? = null,
    substate: String? = null,
): PressPrompt? =
    runCatching {
        val input = buildJsonObject {
            put("state", JsonPrimitive(state.string))
            put("policy", JsonPrimitive(policy.string))
            put("machineState", machineState?.let { JsonPrimitive(it.string) } ?: JsonNull)
            put("substate", substate?.let { JsonPrimitive(it) } ?: JsonNull)
        }
        coreJson.decodeFromString(PressPrompt.serializer().nullable, coffee.crema.core.pressPromptJson(input.toString()))
    }.getOrNull()

/**
 * Whether Brew sends a start for this device: the core's policy is
 * `AppStart`, or this device is a remote, whose hub's core decides (a remote
 * keeps its buttons until the relay carries the hub's GhcInfo).
 */
val MainUiState.appMayStart: Boolean
    get() = startPolicy == StartPolicy.AppStart || proxyRole == "secondary"

/** The prompt Brew draws instead of starting [state], or null when it may start it. */
fun MainUiState.pressPromptFor(state: MachineState): PressPrompt? =
    if (appMayStart) null else pressPrompt(state, startPolicy, machineStateName, machineSubstate)

/** The four prompts Brew draws (null where the app may start), for one composition. */
data class StartPrompts(
    val espresso: PressPrompt?,
    val steam: PressPrompt?,
    val water: PressPrompt?,
    val flush: PressPrompt?,
) {
    companion object {
        val NONE = StartPrompts(null, null, null, null)
    }
}

/** [pressPromptFor] for each flow Brew starts. */
fun MainUiState.startPrompts(): StartPrompts =
    if (appMayStart) StartPrompts.NONE
    else StartPrompts(
        pressPromptFor(MachineState.Espresso),
        pressPromptFor(MachineState.Steam),
        pressPromptFor(MachineState.HotWater),
        pressPromptFor(MachineState.HotWaterRinse),
    )

/** A flow the app starts: espresso, steam, hot water or a flush. */
fun MachineState.isAppStartedFlow(): Boolean =
    this == MachineState.Espresso || this == MachineState.Steam ||
        this == MachineState.HotWater || this == MachineState.HotWaterRinse
