/**
 * `#lib/mqtt/commands.vitest` — a hub's command (#828): power goes through
 * the one-way asks with its authority, and a profile pick is never run.
 */
import { describe, expect, it } from 'vitest';
import { runHubCommand } from './commands.ts';

const on = () => true;

describe('runHubCommand', () => {
	it('sends power through the one-way asks, with its authority', async () => {
		const asked: [boolean, () => boolean][] = [];
		const target = { hubPower: async (wake: boolean, authorized: () => boolean) => (asked.push([wake, authorized]), null) };
		expect(await runHubCommand({ type: 'WakeIfAsleep' }, target, on)).toBeNull();
		expect(await runHubCommand({ type: 'SleepIfIdle' }, target, on)).toBeNull();
		expect(asked).toEqual([
			[true, on],
			[false, on]
		]);
	});

	it("passes on the core's refusal", async () => {
		const target = { hubPower: async () => "This browser doesn't control the DE1" };
		expect(await runHubCommand({ type: 'WakeIfAsleep' }, target, on)).toBe("This browser doesn't control the DE1");
	});

	it('never runs a profile pick', async () => {
		const target = { hubPower: async () => null };
		expect(await runHubCommand({ type: 'SelectProfile', content: { id: 'p-1' } }, target, on)).toBe("Crema doesn't take profile picks from a hub");
	});

	it('says so when the DE1 write fails', async () => {
		const target = { hubPower: async () => Promise.reject(new Error('GATT')) };
		expect(await runHubCommand({ type: 'SleepIfIdle' }, target, on)).toBe("Couldn't reach the DE1");
	});
});
