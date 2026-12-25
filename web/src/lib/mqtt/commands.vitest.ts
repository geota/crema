/**
 * `#lib/mqtt/commands.vitest` — a hub's command (#828): power goes through
 * the one-way asks with its authority, and a profile pick needs its own as it is made.
 */
import { describe, expect, it } from 'vitest';
import { runHubCommand } from './commands.ts';

const on = () => true;
const pickProfile = (): string | null => {
	throw new Error('no pick');
};

describe('runHubCommand', () => {
	it('sends power through the one-way asks, with its authority', async () => {
		const asked: [boolean, () => boolean][] = [];
		const target = { pickProfile, hubPower: async (wake: boolean, authorized: () => boolean) => (asked.push([wake, authorized]), null) };
		expect(await runHubCommand({ type: 'WakeIfAsleep' }, target, on)).toBeNull();
		expect(await runHubCommand({ type: 'SleepIfIdle' }, target, on)).toBeNull();
		expect(asked).toEqual([
			[true, on],
			[false, on]
		]);
	});

	it("passes on the core's refusal", async () => {
		const target = { pickProfile, hubPower: async () => "This browser doesn't control the DE1" };
		expect(await runHubCommand({ type: 'WakeIfAsleep' }, target, on)).toBe("This browser doesn't control the DE1");
	});

	it('makes a profile pick only while authorized, and passes on why not', async () => {
		const picked: string[] = [];
		const target = { hubPower: async () => null, pickProfile: (id: string) => (picked.push(id), id === 'p-1' ? null : 'Finish the current shot first') };
		const pick = (id: string) => ({ type: 'SelectProfile', content: { id } }) as const;
		expect(await runHubCommand(pick('p-1'), target, () => false)).toBe('Commands are off in Crema');
		expect(picked).toEqual([]);
		expect(await runHubCommand(pick('p-1'), target, on)).toBeNull();
		expect(await runHubCommand(pick('p-2'), target, on)).toBe('Finish the current shot first');
	});

	it('says so when the DE1 write fails', async () => {
		const target = { pickProfile, hubPower: async () => Promise.reject(new Error('GATT')) };
		expect(await runHubCommand({ type: 'SleepIfIdle' }, target, on)).toBe("Couldn't reach the DE1");
	});
});
