/**
 * `#lib/history/match.js` — what a person does to a shot's mark and pin, with
 * a message when it fails: nothing changed then.
 */
import { toast } from '#lib/components/shared/toast.svelte.js';
import type { GraphBehind } from '#lib/core/crema-core.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { graphBehindAfterUse } from '#lib/wasm/de1_wasm.js';
import { historyLiveSent } from './live.svelte';
import { getHistoryStore } from './store.svelte';

/** "Use this" on a shot (`on`), which also puts it behind the graph, and its way back. Whether it was done. */
export async function markShot(id: string, on: boolean): Promise<boolean> {
	try {
		// The bags say which shots are the same coffee.
		if (!(await historyLiveSent())) throw new Error('The bags didn’t reach the history');
		await getHistoryStore().markToMatch(id, on);
		const settings = getSettingsStore();
		settings.set('graphBehind', graphBehindAfterUse(settings.current.graphBehind, on) as GraphBehind);
		return true;
	} catch (e) {
		console.warn('[history] a mark failed', e);
		toast.error(on ? 'Couldn’t use this shot to match. Try again in a moment.' : 'Couldn’t stop matching this shot. Try again in a moment.');
		return false;
	}
}

/** Pin a shot, or unpin it, which takes its mark too. */
export async function pinShot(id: string, pinned: boolean): Promise<void> {
	const store = getHistoryStore();
	// The bags say which other marks an unpin in `history.db` clears.
	const ready = pinned || !store.unpinsInStore(id) || (await historyLiveSent());
	if (!ready || !(await store.setPinned(id, pinned))) toast.error('Couldn’t unpin the shot. Try again in a moment.');
}
