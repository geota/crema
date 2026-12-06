/**
 * The start policy on web (#653, #808, #811). Every tap sends its request,
 * as de1app's `start_*` do, and Brew looks the same on every machine: a
 * machine that starts flows only from its group head lights the matching
 * button and waits for the press. The core reports the policy
 * (`StartPolicyChanged`, folded into `UiSnapshot.startPolicy`, which
 * Settings shows) and words a slow start itself (`StartHint`,
 * `FlowNotEntered`).
 */
import { MachineState } from '#lib/core/crema-core.js';

/** A flow the app starts: espresso, steam, hot water or a flush. */
export function isAppStartedFlow(state: MachineState | null | undefined): boolean {
	return (
		state === MachineState.Espresso ||
		state === MachineState.Steam ||
		state === MachineState.HotWater ||
		state === MachineState.HotWaterRinse
	);
}
