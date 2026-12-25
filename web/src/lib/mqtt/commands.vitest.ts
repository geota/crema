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
const armRecipe = async (): Promise<string | null> => {
	throw new Error('no arm');
};

describe('runHubCommand', () => {
	it('sends power through the one-way asks, with its authority', async () => {
		const asked: [boolean, () => boolean][] = [];
		const target = { pickProfile, armRecipe, hubPower: async (wake: boolean, authorized: () => boolean) => (asked.push([wake, authorized]), null) };
		expect(await runHubCommand({ type: 'WakeIfAsleep' }, target, on)).toBeNull();
		expect(await runHubCommand({ type: 'SleepIfIdle' }, target, on)).toBeNull();
		expect(asked).toEqual([
			[true, on],
			[false, on]
		]);
	});

	it("passes on the core's refusal", async () => {
		const target = { pickProfile, armRecipe, hubPower: async () => "This browser doesn't control the DE1" };
		expect(await runHubCommand({ type: 'WakeIfAsleep' }, target, on)).toBe("This browser doesn't control the DE1");
	});

	it('makes a profile pick only while authorized, and passes on why not', async () => {
		const picked: string[] = [];
		const target = { hubPower: async () => null, armRecipe, pickProfile: (id: string) => (picked.push(id), id === 'p-1' ? null : 'Finish the current shot first') };
		const pick = (id: string) => ({ type: 'SelectProfile', content: { id } }) as const;
		expect(await runHubCommand(pick('p-1'), target, () => false)).toBe('Commands are off in Crema');
		expect(picked).toEqual([]);
		expect(await runHubCommand(pick('p-1'), target, on)).toBeNull();
		expect(await runHubCommand(pick('p-2'), target, on)).toBe('Finish the current shot first');
	});

	it('arms a recipe with an authority asked again in its turn, and passes on why not', async () => {
		const armed: string[] = [];
		let commands = true;
		const target = {
			hubPower: async () => null,
			pickProfile,
			// Commands go off while the arm waits its turn.
			armRecipe: async (id: string, refusal: () => string | null) => {
				if (id === 'recipe:late') commands = false;
				const off = refusal();
				if (off === null) armed.push(id);
				return off;
			}
		};
		const pick = (id: string) => ({ type: 'ArmRecipe', content: { id } }) as const;
		expect(await runHubCommand(pick('recipe:white'), target, () => commands)).toBeNull();
		expect(await runHubCommand(pick('recipe:late'), target, () => commands)).toBe('Commands are off in Crema');
		expect(armed).toEqual(['recipe:white']);
	});

	it('says so when the DE1 write fails', async () => {
		const target = { pickProfile, armRecipe, hubPower: async () => Promise.reject(new Error('GATT')) };
		expect(await runHubCommand({ type: 'SleepIfIdle' }, target, on)).toBe("Couldn't reach the DE1");
	});
});
