/**
 * `#lib/mqtt/commands.js` — a command from the hub, after the core's
 * `parse_mqtt_command` let it through, run behind the gates a LAN remote's
 * command meets on a hub (#828; Android's `MachineCommands.run` for a peer).
 *
 *  - Power: the core's one-way headless wake or sleep (`WakeIfAsleep`,
 *    `SleepIfIdle`), which checks the DE1 again when it writes: never the
 *    power button's request, whose Idle is Stop's write and would end a
 *    shot started since the parse (#1294).
 *  - Profile: the pick lock a remote's pick meets (a shot, or a guided brew
 *    on this browser), then Brew's own profile pick. On the recipe boot the
 *    core's pick gate decides, as for every pick, with origin `headless`
 *    (`mqtt`); a pick that would end a recipe run armed or between steps is
 *    refused, since nobody at the machine chose to end it.
 *
 * Each answers `null` when the command ran, or why it was refused.
 */
import { HeadlessSource, PickTarget, type MqttCommand } from '#lib/core/crema-core.js';
import { brewPickLock, getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { currentPickLockInput } from '#lib/brew/load-verdict.js';
import { recipeBootGate } from '#lib/brew/pick-gate.js';
import { getProfileStore } from '#lib/profiles/index.js';

/** What a profile pick from the hub needs. */
export interface ProfilePickGates {
	/** Whether this browser has the profile. */
	has(id: string): boolean;
	/** On the recipe boot, the core's gate; `undefined` on the facade. */
	gate(id: string): { allowed: boolean; message: string | null; endsRun: boolean } | undefined;
	/** On the facade, the pick lock's note, or `null`. */
	lockNote(): string | null;
	/** Make the pick. */
	pick(id: string): void;
}

/** Refused when commands went off (or the link they came on) before the command ran. */
export const COMMANDS_OFF = 'Commands are off in Crema';
/** Refused when the pick would end the recipe someone is making. */
export const ENDS_RECIPE = 'Finish the recipe first';
/** Refused when the profile went away between the select's list and the pick. */
export const NO_SUCH_PROFILE = 'That profile isn’t on this browser';

/** A profile pick from the hub: `null` when picked, or why not. */
export function pickProfileFromHub(id: string, gates: ProfilePickGates): string | null {
	if (!gates.has(id)) return NO_SUCH_PROFILE;
	const gate = gates.gate(id);
	if (gate !== undefined) {
		if (!gate.allowed) return gate.message ?? "Couldn't check what's running";
		if (gate.endsRun) return ENDS_RECIPE;
	} else {
		const note = gates.lockNote();
		if (note !== null) return note;
	}
	gates.pick(id);
	return null;
}

/** The app's gates. */
export const appProfileGates: ProfilePickGates = {
	has: (id) => getProfileStore().get(id) !== undefined,
	gate: (id) => recipeBootGate({ target: PickTarget.Profile, id, origin: { kind: 'headless', content: HeadlessSource.Mqtt } }),
	lockNote: () => brewPickLock(currentPickLockInput())?.note ?? null,
	pick: (id) => getBrewSelectionStore().pickProfile(id)
};

/** What running a command needs from the app. */
export interface CommandTarget {
	/**
	 * The one-way wake (`true`) or sleep: `null` once written, or why not.
	 * `authorized` is checked again just before the write.
	 */
	hubPower(wake: boolean, authorized: () => boolean): Promise<string | null>;
	/** Why a profile pick can't go to the DE1 now (it would be queued, deferred or retried), or `null`. */
	hubPickBlocked(): Promise<string | null>;
	/** The same checks with no await, repeated at the pick itself. */
	hubPickBlockedNow(): string | null;
}

/** Run `command`: `null` when it ran, or why it was refused. */
export async function runHubCommand(
	command: MqttCommand,
	target: CommandTarget,
	gates: ProfilePickGates = appProfileGates,
	authorized: () => boolean = () => true
): Promise<string | null> {
	try {
		switch (command.type) {
			case 'WakeIfAsleep':
				return await target.hubPower(true, authorized);
			case 'SleepIfIdle':
				return await target.hubPower(false, authorized);
			case 'SelectProfile': {
				// Applied now or refused (#1295 review): nothing from MQTT
				// waits in the profile sync without its authority.
				const blocked = await target.hubPickBlocked();
				if (blocked !== null) return blocked;
				// The same live authority as power, at the pick itself.
				if (!authorized()) return COMMANDS_OFF;
				return target.hubPickBlockedNow() ?? pickProfileFromHub(command.content.id, gates);
			}
		}
	} catch {
		return "Couldn't reach the DE1";
	}
}
