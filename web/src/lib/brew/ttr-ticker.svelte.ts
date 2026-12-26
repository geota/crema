/**
 * The time to ready on a card, counted down a second at a time between the
 * core's views (#1485; Android's `rememberTtrTick`). Call it while a component
 * initialises: nothing runs with the card gone or the tab hidden, nor once the
 * seconds are over.
 */
import type { TimeToReadyView, TtrTick } from '#lib/core/crema-core.js';
import { timeToReadyTick } from './time-to-ready.js';

export function ttrTicker(
	/** The core's latest view. */
	view: () => TimeToReadyView | null | undefined,
	/** When it came, on this device's wall clock. */
	fromWallMs: () => number | null | undefined
): { readonly current: TtrTick | null } {
	let now = $state(Date.now());
	let hidden = $state(document.hidden);
	// A view newer than the last look starts at its own seconds.
	const tick = $derived(timeToReadyTick(view(), now - (fromWallMs() ?? now)));

	$effect(() => {
		const onVisibility = (): void => {
			hidden = document.hidden;
			now = Date.now();
		};
		document.addEventListener('visibilitychange', onVisibility);
		return () => document.removeEventListener('visibilitychange', onVisibility);
	});

	$effect(() => {
		if (hidden || tick?.nextMs == null) return;
		const timer = setTimeout(() => (now = Date.now()), tick.nextMs);
		return () => clearTimeout(timer);
	});

	return {
		get current() {
			return tick;
		}
	};
}
