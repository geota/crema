/**
 * `#lib/mqtt/commands.vitest` — a hub's command behind the LAN remote's gates
 * (#828): power goes to the machine request, a profile pick meets the pick
 * lock (or the recipe boot's gate) and never ends a recipe run.
 */
import { describe, expect, it } from 'vitest';
import { MachineState } from '#lib/core/crema-core.js';
import { ENDS_RECIPE, NO_SUCH_PROFILE, pickProfileFromHub, runHubCommand, type ProfilePickGates } from './commands.ts';

function gates(over: Partial<ProfilePickGates> = {}): ProfilePickGates & { picked: string[] } {
	const picked: string[] = [];
	return {
		picked,
		has: () => true,
		gate: () => undefined,
		lockNote: () => null,
		pick: (id) => picked.push(id),
		...over
	};
}

describe('pickProfileFromHub', () => {
	it('picks when nothing holds the pick', () => {
		const g = gates();
		expect(pickProfileFromHub('p1', g)).toBeNull();
		expect(g.picked).toEqual(['p1']);
	});

	it('refuses with the pick lock on the facade', () => {
		const g = gates({ lockNote: () => 'Finish the current brew first' });
		expect(pickProfileFromHub('p1', g)).toBe('Finish the current brew first');
		expect(g.picked).toEqual([]);
	});

	it("follows the recipe boot's gate, and never ends a run", () => {
		const refused = gates({ gate: () => ({ allowed: false, message: 'Finish the shot first', endsRun: false }) });
		expect(pickProfileFromHub('p1', refused)).toBe('Finish the shot first');
		const ends = gates({ gate: () => ({ allowed: true, message: null, endsRun: true }) });
		expect(pickProfileFromHub('p1', ends)).toBe(ENDS_RECIPE);
		expect(ends.picked).toEqual([]);
		const free = gates({ gate: () => ({ allowed: true, message: null, endsRun: false }), lockNote: () => 'unused' });
		expect(pickProfileFromHub('p1', free)).toBeNull();
		expect(free.picked).toEqual(['p1']);
	});

	it('refuses a profile this browser no longer has', () => {
		const g = gates({ has: () => false });
		expect(pickProfileFromHub('gone', g)).toBe(NO_SUCH_PROFILE);
		expect(g.picked).toEqual([]);
	});
});

describe('runHubCommand', () => {
	it('sends power as the power button does', async () => {
		const asked: MachineState[] = [];
		const target = { requestMachineState: async (s: MachineState) => void asked.push(s) };
		expect(await runHubCommand({ type: 'Wake' }, target, gates())).toBeNull();
		expect(await runHubCommand({ type: 'Sleep' }, target, gates())).toBeNull();
		expect(asked).toEqual([MachineState.Idle, MachineState.Sleep]);
	});

	it('says so when the DE1 write fails', async () => {
		const target = { requestMachineState: async () => Promise.reject(new Error('GATT')) };
		expect(await runHubCommand({ type: 'Sleep' }, target, gates())).toBe("Couldn't reach the DE1");
	});
});
