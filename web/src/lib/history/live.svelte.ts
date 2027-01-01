/**
 * `#lib/history/live.js` — the live bags, roasters and custom methods, kept in
 * `history.db` (stage 2). The store tells by them which coffee a shot's bag is
 * now, for the shot to match and the shots behind the graph: without them a
 * renamed bag's shots keep the name they were pulled under.
 *
 * They go in this tab's write order whenever they change, wherever that
 * happens, and again once a history opens. The History page's own `live` call
 * is stage 1's, for the index.
 */
import { getBeanLibraryStore } from '#lib/bean/store.svelte.js';
import { getCustomMethodStore } from '#lib/brew/custom-methods.svelte.js';
import type { Live } from '#lib/history-db/protocol.js';
import { historyLive } from './index-query';
import { getHistoryStore, type HistoryStore } from './store.svelte';

export interface KeepLiveDeps {
	store: Pick<HistoryStore, 'loaded' | 'health' | 'setLive'>;
	/** The libraries now; null while they can't be read, which says nothing of them. */
	live: () => Live | null;
}

let current: KeepLiveDeps | null = null;

/** The app's libraries. */
function appLive(): Live | null {
	const library = getBeanLibraryStore();
	const unread = library.libraryRead === 'unavailable' || library.libraryRead === 'corrupt';
	if (unread && library.beans.length === 0) return null;
	return historyLive({
		beans: library.beans,
		roaster: (id) => library.getRoaster(id),
		methods: getCustomMethodStore().everything
	});
}

/** The app's own. The library is made here if nothing has yet, with its load migration: not in the effect. */
function appDeps(): KeepLiveDeps {
	getBeanLibraryStore();
	return { store: getHistoryStore(), live: appLive };
}

/** Keeps them in the history until the answer is called. Once the app is up: the library may be written. */
export function keepHistoryLive(deps: KeepLiveDeps = appDeps()): () => void {
	current = deps;
	const stop = $effect.root(() => {
		$effect(() => {
			const live = deps.live();
			if (live && deps.store.loaded && deps.store.health === 'ok') void deps.store.setLive(live);
		});
	});
	return () => {
		stop();
		if (current === deps) current = null;
	};
}

/**
 * They are in the history as they are now: before a restore's shots, before a
 * mark, and before the shots behind the graph are read. False when the history
 * didn't take them. Libraries that can't be read say nothing, which is fine.
 */
export async function historyLiveSent(): Promise<boolean> {
	const live = current?.live();
	return !live || current!.store.setLive(live);
}
