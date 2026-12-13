/**
 * A recipe run's hand brew in History (the pre-flip check, #1060's screens):
 * a run made on the runner with no scale has no telemetry, but it wasn't
 * logged afterwards, so it never reads "· logged"; and a row with no bean
 * and no grind has no bean line, never a lone "—". A row typed in by hand
 * still reads "· logged".
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { ShotRow as Row } from '#lib/history/model.js';
import ShotRow from './ShotRow.svelte';
import PhoneShotRow from './PhoneShotRow.svelte';

const mounted: ReturnType<typeof mount>[] = [];
afterEach(() => {
	for (const m of mounted.splice(0)) unmount(m);
	document.body.innerHTML = '';
});

function row(extra: Partial<Row> = {}): Row {
	return {
		formatVersion: 3,
		id: 'shot:019e5fb5-00001-7000-8000-000000000001',
		completedAt: 1_790_000_000_000,
		profileName: null,
		stopReason: null,
		metadata: { dose: 17, waterG: 220 },
		brewMethod: 'aeropress',
		recipeName: 'Example AeroPress',
		record: { duration: 7_000 },
		summary: { v: 1, sampleCount: 0, brewSampleCount: 0, peakPressure: 0, peakTemp: 0 },
		...extra
	} as unknown as Row;
}

const RUN = { runId: 'run:019e5fb5-0000-7000-8000-000000000002', stepId: 's_fill0001', stepNo: 1, stepCount: 4 };

function render(shot: Row): { phone: HTMLElement; wide: HTMLElement } {
	const phone = document.body.appendChild(document.createElement('div'));
	const wide = document.body.appendChild(document.createElement('div'));
	mounted.push(mount(PhoneShotRow, { target: phone, props: { shot, syncPip: 'local', syncTitle: '', onclick: () => {} } }));
	mounted.push(mount(ShotRow, { target: wide, props: { shot, onclick: () => {} } }));
	flushSync();
	return { phone, wide };
}

it("a recipe run's hand brew isn't \"logged\", and no bean means no bean line", () => {
	const { phone, wide } = render(row({ run: RUN }));
	expect(phone.querySelector('.psr-name')?.textContent).toBe('Example AeroPress');
	expect(phone.querySelector('.psr-logged')).toBeNull();
	expect(phone.querySelector('.psr-bean')).toBeNull();
	expect(wide.textContent).not.toContain('logged');
});

it('a brew logged by hand still says so', () => {
	const { phone, wide } = render(row());
	// With its space: "Example AeroPress · logged", not "AeroPress· logged".
	expect(phone.querySelector('.psr-name')?.textContent).toBe('Example AeroPress · logged');
	expect(wide.querySelector('.hi-row-logged')).not.toBeNull();
});
