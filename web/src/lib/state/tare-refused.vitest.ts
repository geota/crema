/**
 * A tare the core refuses tells the user why (geota/crema#50, #1120): the
 * toast and the log name what is running.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { getToasts, dismissToast } from '#lib/components/shared/toast.svelte.js';
import type { Event as CoreEvent } from '#lib/core/crema-core.js';

afterEach(() => {
	for (const t of getToasts()) dismissToast(t.id);
});

/** The app after `event` came back from its Tare. */
async function tareAnswered(event: CoreEvent) {
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const core = new Proxy(
		{ tareScale: async () => ({ events: [event], commands: [] }) },
		{
			get: (target, prop) =>
				prop in target ? Reflect.get(target, prop) : async () => ({ events: [], commands: [] })
		}
	);
	const app = new CremaApp(core as never, null);
	await app.tareScale();
	return { toasts: getToasts().map((t) => t.message), log: app.state.current.eventLog[0]?.text };
}

describe('a refused tare', () => {
	it('names the water while hot water pours', async () => {
		const { toasts, log } = await tareAnswered({ type: 'TareRefusedHotWater' });
		expect(toasts).toEqual([
			'Tare ignored — hot water is pouring. Taring now would lose the weight poured so far.'
		]);
		expect(log).toBe('Tare refused — hot water is pouring');
	});

	it('names the shot during a shot', async () => {
		const { toasts, log } = await tareAnswered({ type: 'TareRefusedMidShot' });
		expect(toasts).toEqual([
			'Tare ignored — a shot is running. Taring now would break stop-at-weight.'
		]);
		expect(log).toBe('Tare refused — a shot is pouring');
	});
});

describe('a tare sent', () => {
	it('is logged with the line the core gives, and shows no toast', async () => {
		const line = 'Tare sent: by hand (scale 200.0 g)';
		const { toasts, log } = await tareAnswered({ type: 'ScaleTrail', content: { line } });
		expect(toasts).toEqual([]);
		expect(log).toBe(line);
	});
});
