/** The Phase card says what ended a finished step, in the core's words. */
import '#lib/testing/dom-stubs.js';
import { afterEach, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { StepTint, type ShotStep } from '#lib/core/crema-core.js';
import type { ProfileSegment } from '#lib/profiles/index.js';
import PhaseIndicatorCard from './PhaseIndicatorCard.svelte';

let host: ReturnType<typeof mount> | null = null;
afterEach(() => {
	if (host) unmount(host);
	host = null;
	document.body.innerHTML = '';
});

const segment = (name: string, time: number): ProfileSegment =>
	({ id: name, name, time, exit: { metric: 'pressure', compare: 'over', threshold: 4 } }) as ProfileSegment;

const fill: ShotStep = {
	step: 0,
	name: 'Fill',
	startMs: 0,
	endMs: 6000,
	running: false,
	tint: StepTint.Pressure,
	short: '4 bar',
	long: 'Reached 4 bar',
	time: '6 s',
	brief: '4 bar · 6s',
	averages: '2.0 bar · 4.8 ml/s'
};

function times(steps: ShotStep[], running = true): (string | undefined)[] {
	host = mount(PhaseIndicatorCard, {
		target: document.body,
		props: {
			running,
			seconds: 7,
			frame: 1,
			segments: [segment('Fill', 10), segment('Soak', 3), segment('Hold', 30)],
			steps
		}
	});
	flushSync();
	return [...document.querySelectorAll('.crema-phase-row-time')].map((e) => e.textContent?.trim());
}

it('a finished step shows what ended it, the others their set time', () => {
	const read = times([fill, { ...fill, step: 1, name: 'Soak', running: true, brief: '1s' }]);
	expect(read[0]).toBe('4 bar · 6s');
	expect(read[1]).toMatch(/^3\s*s$/);
	expect(read[2]).toMatch(/^30\s*s$/);
	// The symbol of what a step waits for goes once it is over.
	const rows = [...document.querySelectorAll('.crema-phase-row-time')];
	expect(rows.map((r) => r.querySelector('i, svg') !== null)).toEqual([false, true, true]);
});

it('between shots it shows the profile as set, never the last shot', () => {
	expect(times([fill], false)[0]).toMatch(/^10\s*s$/);
	expect(document.querySelectorAll('.is-active, .is-past')).toHaveLength(0);
	expect(document.querySelector('.crema-phase-name')?.textContent).toBe('Idle');
});
