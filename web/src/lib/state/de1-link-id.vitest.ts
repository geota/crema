/**
 * #1029: the core keeps a wake across a link drop only for the same DE1, so
 * the shell names the DE1 of every new link, before it says the link is
 * ready. A real wasm core in a real `CremaApp`.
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
});
