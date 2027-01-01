import { flushSync } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import type { Live } from '#lib/history-db/protocol.js';
import type { HistoryHealth } from './store.svelte';
import { historyLiveSent, keepHistoryLive } from './live.svelte';

const named = (name: string): Live => ({ beans: [{ beanId: 'bag-1', name, roaster: null, tags: [] }], methods: [] });
let stop = (): void => {};
afterEach(() => stop());

describe('the live libraries', () => {
	it('go to the history once it is open, at each change, and after it opens again', () => {
		const sent: string[] = [];
		let live = $state.raw<Live | null>(named('Example'));
		let health = $state<HistoryHealth>('loading');
		const store = {
			get loaded() {
				return health === 'ok';
			},
			get health() {
				return health;
			},
			setLive: async (l: Live) => sent.push(l.beans[0].name) > 0
		};
		stop = keepHistoryLive({ store, live: () => live });
		flushSync();
		expect(sent).toEqual([]);
		health = 'ok';
		flushSync();
		live = named('Renamed');
		flushSync();
		expect(sent).toEqual(['Example', 'Renamed']);
		// A library that can't be read says nothing of its bags.
		live = null;
		flushSync();
		live = named('Renamed');
		health = 'loading';
		flushSync();
		health = 'ok';
		flushSync();
		expect(sent).toEqual(['Example', 'Renamed', 'Renamed']);
	});

	it('are there before a restore goes on', async () => {
		let landed = false;
		let fails = false;
		const store = {
			loaded: false,
			health: 'loading' as HistoryHealth,
			setLive: async () => {
				await Promise.resolve();
				return (landed = !fails);
			}
		};
		stop = keepHistoryLive({ store, live: () => named('Example') });
		expect(await historyLiveSent()).toBe(true);
		expect(landed).toBe(true);
		fails = true;
		expect(await historyLiveSent()).toBe(false);
		stop();
		expect(await historyLiveSent()).toBe(false);
		// A library that can't be read isn't there, whatever the history took before.
		fails = false;
		stop = keepHistoryLive({ store, live: () => null });
		expect(await historyLiveSent()).toBe(false);
	});
});
