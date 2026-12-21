/**
 * `#lib/mqtt/commands.vitest` — a hub's command behind the LAN remote's gates
 * (#828): power goes to the machine request, a profile pick meets the pick
 * lock (or the recipe boot's gate) and never ends a recipe run.
 */
import { describe, expect, it } from 'vitest';
import { COMMANDS_OFF, ENDS_RECIPE, NO_SUCH_PROFILE, pickProfileFromHub, runHubCommand, type ProfilePickGates } from './commands.ts';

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
	/** Nothing holds a pick back. */
	const free = { hubPickBlocked: async () => null, hubPickBlockedNow: () => null };

	it('applies a profile pick now or refuses it, never leaves it to wait (#1295 review)', async () => {
		const pick = { type: 'SelectProfile', content: { id: 'p-1' } } as const;
		// It would wait for the next connect, recipe work or an upload: refused.
		for (const why of ["The DE1 isn't connected", 'The DE1 is still taking another change; try again']) {
			const g = gates();
			const target = { ...free, hubPower: async () => null, hubPickBlocked: async () => why };
			expect(await runHubCommand(pick, target, g, () => true)).toBe(why);
			expect(g.picked).toEqual([]);
		}
		// Something queued while the sync status was read: checked again at the pick.
		const g = gates();
		const late = { ...free, hubPower: async () => null, hubPickBlockedNow: () => 'The DE1 is still taking another change; try again' };
		expect(await runHubCommand(pick, late, g, () => true)).toBe('The DE1 is still taking another change; try again');
		expect(g.picked).toEqual([]);
	});

	it('sends power through the one-way asks, never the power button', async () => {
		const asked: boolean[] = [];
		const target = { ...free, hubPower: async (wake: boolean) => (asked.push(wake), null) };
		expect(await runHubCommand({ type: 'WakeIfAsleep' }, target, gates())).toBeNull();
		expect(await runHubCommand({ type: 'SleepIfIdle' }, target, gates())).toBeNull();
		expect(asked).toEqual([true, false]);
		expect('requestMachineState' in target).toBe(false);
	});

	it("passes on the core's refusal", async () => {
		const target = { ...free, hubPower: async () => "This browser doesn't control the DE1" };
		expect(await runHubCommand({ type: 'WakeIfAsleep' }, target, gates())).toBe("This browser doesn't control the DE1");
	});

	it('a profile pick meets the same live authority as power, at the pick (#1295 review)', async () => {
		const g = gates();
		const target = { ...free, hubPower: async () => null };
		const pick = { type: 'SelectProfile', content: { id: 'p-1' } } as const;
		expect(await runHubCommand(pick, target, g, () => false)).toBe(COMMANDS_OFF);
		expect(g.picked).toEqual([]);
		expect(await runHubCommand(pick, target, g, () => true)).toBeNull();
		expect(g.picked).toEqual(['p-1']);
	});

	it('says so when the DE1 write fails', async () => {
		const target = { ...free, hubPower: async () => Promise.reject(new Error('GATT')) };
		expect(await runHubCommand({ type: 'SleepIfIdle' }, target, gates())).toBe("Couldn't reach the DE1");
	});
});
