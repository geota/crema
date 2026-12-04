/**
 * The start policy on web (#653): whether the app may start a flow on this
 * DE1, and the "Press … on the group head" prompt drawn where Start was when
 * it may not.
 *
 * The rule is the core's: `de1_domain::start_policy` (de1app's
 * `ghc_required`) decides, the core reports it as `StartPolicyChanged`
 * (folded into `UiSnapshot.startPolicy`) and refuses any start it would
 * block; `de1_domain::press_prompt` words the prompt and says whether a press
 * would work now. This module only calls the wasm bridge.
 */
import {
	StartPolicy,
	type MachineState,
	type PressPrompt,
	type SubState
} from '#lib/core/crema-core.js';
import { pressPromptJson } from '#lib/wasm/de1_wasm.js';

/** Whether the Brew controls may send a start: only under `AppStart`. */
export function appMayStart(policy: StartPolicy): boolean {
	return policy === StartPolicy.AppStart;
}

/**
 * The core's prompt for starting `state` with the machine as it reports now
 * (`de1_domain::press_prompt`), or `null` for a state the app doesn't start or
 * before the wasm loads.
 */
export function pressPrompt(
	state: MachineState,
	machineState: MachineState | null = null,
	substate: SubState | null = null
): PressPrompt | null {
	try {
		return JSON.parse(pressPromptJson(JSON.stringify({ state, machineState, substate }))) as PressPrompt | null;
	} catch {
		return null;
	}
}
