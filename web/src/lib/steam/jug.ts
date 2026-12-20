import { getBeanStore } from '#lib/bean/index.js';
import type { Container } from '#lib/core/crema-core.js';
import type { WeightUnit } from '#lib/settings/index.js';
import { milkText } from './copy.js';

/** The name of the container the core names, for "in Small jug"; null when it isn't in the library. */
export function jugName(id: string | null | undefined): string | null {
	return id == null ? null : (getBeanStore().containers.find((c) => c.id === id)?.name ?? null);
}

/** "226 g empty · holds 350 g" under a jug's name in a recipe, or what naming none means. */
export function jugSub(jug: Container | undefined, unit: WeightUnit): string {
	if (!jug) return 'Whichever one is on the scale';
	return `${milkText(jug.emptyG, unit)} empty${jug.capacityG == null ? '' : ` · holds ${milkText(jug.capacityG, unit)}`}`;
}
