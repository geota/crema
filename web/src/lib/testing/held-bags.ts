import type { BagOf, HistoryBags as Held, SetBags } from '#lib/history-db/protocol.js';
import { HistoryBags } from '#lib/history/history-bags.js';
import type { BeanLibraryStore } from '#lib/bean/store.svelte.js';

/**
 * A page whose bags' weights history.db holds (X70), for a component's test:
 * the real coordinator over a file that is only these weights. `take` is a
 * shot landing there. `release` gives the library its weights back.
 */
export async function heldBags(library: BeanLibraryStore) {
	let bags: BagOf[] = [];
	const client = {
		read: async <T>() => structuredClone({ id: 'test', bags } satisfies Held) as T,
		once: async <T>(name: string, arg?: unknown) => {
			if (name === 'reconcileBags') bags = structuredClone((arg as { bags: BagOf[] }).bags);
			if (name === 'setBags') {
				const { bags: set, all } = arg as SetBags;
				bags = [...(all ? [] : bags.filter((b) => !set.some((s) => s.beanId === b.beanId))), ...structuredClone(set)];
			}
			return structuredClone({ id: 'test', bags }) as T;
		}
	};
	const coordinator = new HistoryBags(client as ConstructorParameters<typeof HistoryBags>[0], library, async () => []);
	await coordinator.reconcile();
	const of = (id: string) => bags.find((b) => b.beanId === id)?.weight;
	return {
		of,
		take(id: string, grams: number) { of(id)!.remaining -= grams; },
		release() { coordinator.close(); library.bagsAreOwn(); }
	};
}
