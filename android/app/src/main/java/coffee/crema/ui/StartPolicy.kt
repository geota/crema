package coffee.crema.ui

import coffee.crema.core.MachineState
import coffee.crema.core.PressPrompt
import coffee.crema.core.StartPolicy
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject

/*
 * The start policy on Android (#653, #808, #811): whether this DE1 starts
 * flows only from its group head, and the "Press … on the group head" prompt
 * Brew shows after a tap on such a machine. The rule is the core's:
 * `de1_domain::start_policy` (de1app's `ghc_required`) decides and the core
 * reports it as `StartPolicyChanged` (MainUiState.startPolicy). It changes
 * what Brew shows, not what it sends: every tap sends its request, as
 * de1app's `start_*` do, and on a `GroupHeadOnly` machine that lights the
 * matching button. `de1_domain::press_prompt` words the prompt and says
 * whether a press would work now. This file only calls the bridge.
 */

/**
 * The core's prompt for [state] under [policy] with the machine as it reports
 * now ([machineState], the raw [substate] name): null unless `GroupHeadOnly`,
 * or for a state the app doesn't start. A failed core call (never expected)
 * is null.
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
 * The DE1 starts flows only from its group head (`ghc_required`): Brew's
 * buttons read Ready. A remote shows its buttons as on any machine (its
 * hub's core decides).
 */
val MainUiState.groupHeadOnly: Boolean
    get() = startPolicy == StartPolicy.GroupHeadOnly && proxyRole != "secondary"

/** The prompt Brew draws for [state] while a tap has lit its group-head button. */
fun MainUiState.pressPromptFor(state: MachineState): PressPrompt? =
    if (groupHeadArmed == state) pressPrompt(state, startPolicy, machineStateName, machineSubstate) else null

/** Brew's start words for one composition: the four prompts (null where no
 *  tap lit the button) and whether the buttons read Ready. */
data class StartPrompts(
    val espresso: PressPrompt?,
    val steam: PressPrompt?,
    val water: PressPrompt?,
    val flush: PressPrompt?,
    val groupHead: Boolean = false,
) {
    /** A resting chip's sub line: "Ready · …" on a group-head machine. */
    fun sub(sub: String, active: Boolean): String = if (groupHead && !active) "Ready \u00b7 $sub" else sub

    companion object {
        val NONE = StartPrompts(null, null, null, null)
    }
}

/** [pressPromptFor] for each flow Brew starts. */
fun MainUiState.startPrompts(): StartPrompts =
    StartPrompts(
        pressPromptFor(MachineState.Espresso),
        pressPromptFor(MachineState.Steam),
        pressPromptFor(MachineState.HotWater),
        pressPromptFor(MachineState.HotWaterRinse),
        groupHeadOnly,
    )

/** A flow the app starts: espresso, steam, hot water or a flush. */
fun MachineState.isAppStartedFlow(): Boolean =
    this == MachineState.Espresso || this == MachineState.Steam ||
        this == MachineState.HotWater || this == MachineState.HotWaterRinse
