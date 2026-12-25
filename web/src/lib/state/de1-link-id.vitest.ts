/**
 * #1029: the core keeps a wake across a link drop only for the same DE1, so
 * the shell names the DE1 of every new link, before it says the link is
 * ready. A real wasm core in a real `CremaApp`.
 *
 * These pin the id only: they call `onState` themselves, so they don't go
 * through `De1Manager`'s `attach`, where the core is reset for another DE1.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useCoreFakeTimers, useRealCoreTimers } from '#lib/testing/core-clock.js';

beforeEach(() => {
	localStorage.clear();
	useCoreFakeTimers();
});

afterEach(() => {
	useRealCoreTimers();
	vi.restoreAllMocks();
});

describe('the DE1 a link is to', () => {
	it('is named on every connect, before the link is ready, and empty when not known', async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const core = await loadCore();
		core.reset();
		const heard: string[] = [];
		const name = core.setDe1LinkId.bind(core);
		vi.spyOn(core, 'setDe1LinkId').mockImplementation((id) => {
			heard.push(`id ${id}`);
			return name(id);
		});
		const idle = core.idleSleep.bind(core);
		vi.spyOn(core, 'idleSleep').mockImplementation((input, nowMs) => {
			if (input.type === 'Link') heard.push(input.content.ready ? 'ready' : 'down');
			return idle(input, nowMs);
		});
		const app = new CremaApp(core, null);
		const link = (app as unknown as { de1: { callbacks: { onState(s: string): void } } }).de1.callbacks;
		const deviceId = (id: string | null) =>
			app.state.patch({ de1Diagnostics: { ...app.state.current.de1Diagnostics, deviceId: id } });
		deviceId('machine-a');
		link.onState('ready');
		link.onState('ready');
		link.onState('reconnecting');
		link.onState('subscribing');
		link.onState('ready');
		link.onState('disconnected');
		deviceId(null);
		link.onState('ready');
		await vi.advanceTimersByTimeAsync(0);
		expect(heard).toEqual([
			'id machine-a', 'ready', 'down',
			'id machine-a', 'ready', 'down',
			'id ', 'ready'
		]);
	});

	/** #1095: a steam that ends before the DE1's serial is read waits for it
	 *  under the link's id, so a drop doesn't lose it, nor hand it to another. */
	for (const [back, filed] of [['machine-a', true], ['machine-b', false]] as const) {
		it(`a stop before the serial, then a drop: ${back} ${filed ? 'gets' : "doesn't get"} it`, async () => {
			const { loadCore } = await import('#lib/core/index.js');
			const { CremaApp } = await import('#lib/state/app.svelte.js');
			const core = await loadCore();
			await core.reset();
			const app = new CremaApp(core, null);
			const link = (app as unknown as { de1: { callbacks: { onState(s: string): void } } }).de1.callbacks;
			const connect = async (id: string) => {
				app.state.patch({ de1Diagnostics: { ...app.state.current.de1Diagnostics, deviceId: id } });
				link.onState('ready');
				await vi.advanceTimersByTimeAsync(0);
			};
			// The UI state outlives an app: the test before left it ready.
			link.onState('disconnected');
			let now = performance.now();
			const de1State = (state: number, substate: number) =>
				core.onNotification('De1State', new Uint8Array([state, substate]), (now += 5_000));
			await connect('machine-a');
			await de1State(5, 7);
			const ended = await de1State(2, 0);
			expect(ended.events.map((e) => e.type)).toContain('SteamStopRecorded');
			expect(ended.events.map((e) => e.type)).not.toContain('SteamCalibrationChanged');
			await core.de1LinkLost();
			link.onState('reconnecting');
			await connect(back);
			await de1State(2, 0);
			const serial = new Uint8Array(20);
			serial.set([4, 0x80, 0x38, 0x30, 0x92, 0x10]); // SerialNumber (0x803830): 4242
			const read = await core.onNotification('De1MmrRead', serial, (now += 1_000));
			expect(read.events.some((e) => e.type === 'SteamCalibrationChanged')).toBe(filed);
		});
	}
});
