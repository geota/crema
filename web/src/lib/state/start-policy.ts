/**
 * The start policy on web (#653, #808, #811): whether this DE1 starts flows
 * only from its group head, and the "Press … on the group head" prompt Brew
 * shows after a tap on such a machine.
 *
 * The rule is the core's: `de1_domain::start_policy` (de1app's
 * `ghc_required`) decides and the core reports it as `StartPolicyChanged`
 * (folded into `UiSnapshot.startPolicy`). It changes what Brew shows, not
 * what it sends: every tap sends its request, as de1app's `start_*` do, and
 * on a `GroupHeadOnly` machine that lights the matching button.
 * `de1_domain::press_prompt` words the prompt and says whether a press would
 * work now. This module only calls the wasm bridge.
 */
import {
	MachineState,
	StartPolicy,
	type PressPrompt,
	type SubState
} from '#lib/core/crema-core.js';
import { pressPromptJson } from '#lib/wasm/de1_wasm.js';

/** The machine starts flows only from its group head (`ghc_required`). */
export function groupHeadOnly(policy: StartPolicy): boolean {
	return policy === StartPolicy.GroupHeadOnly;
}

/**
 * The core's prompt for `state` under `policy` with the machine as it
 * reports now (`de1_domain::press_prompt`): `null` unless `GroupHeadOnly`,
 * for a state the app doesn't start, or before the wasm loads.
 */
export function pressPrompt(
	state: MachineState,
	policy: StartPolicy,
	machineState: MachineState | null = null,
	substate: SubState | null = null
): PressPrompt | null {
	try {
		return JSON.parse(
			pressPromptJson(JSON.stringify({ state, policy, machineState, substate }))
		) as PressPrompt | null;
	} catch {
		return null;
	}
}

/** A flow the app starts: espresso, steam, hot water or a flush. */
export function isAppStartedFlow(state: MachineState | null | undefined): boolean {
	return (
		state === MachineState.Espresso ||
		state === MachineState.Steam ||
		state === MachineState.HotWater ||
		state === MachineState.HotWaterRinse
	);
}
