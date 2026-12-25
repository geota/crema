import { expect, it } from 'vitest';

import { applyEvent, INITIAL_SNAPSHOT } from './ui-state.svelte';

type Event = Parameters<typeof applyEvent>[1];
const reading = (weight: number, flow: number) => ({ type: 'ScaleReading', content: { weight, flow } }) as Event;

it('a brew scale that goes quiet shows no weight and no flow, until it reads again', () => {
	const live = applyEvent(INITIAL_SNAPSHOT, reading(120, 4.2));
	expect([live.scaleWeight, live.scaleFlow]).toEqual([120, 4.2]);
	const stale = applyEvent(live, { type: 'ScaleStale' } as Event);
	expect([stale.scaleWeight, stale.scaleFlow]).toEqual([null, null]);
	const back = applyEvent(stale, reading(121, 1.5));
	expect([back.scaleWeight, back.scaleFlow]).toEqual([121, 1.5]);
});
