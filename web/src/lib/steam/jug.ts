import { getBeanStore } from '#lib/bean/index.js';

/** The name of the container the core names, for "in Small jug"; null when it isn't in the library. */
export function jugName(id: string | null | undefined): string | null {
	return id == null ? null : (getBeanStore().containers.find((c) => c.id === id)?.name ?? null);
}
