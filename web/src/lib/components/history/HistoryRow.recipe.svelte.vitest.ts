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
import type { RunRowView } from '#lib/core/crema-core.js';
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

/** A shot's summary with a curve. */
const CURVE = { v: 1, sampleCount: 9, brewSampleCount: 0, peakPressure: 9, peakTemp: 92, spark: btoa(String.fromCharCode(1, 1, 0, ...new Array<number>(192).fill(127))) };

const RUN = { runId: 'run:019e5fb5-0000-7000-8000-000000000002', stepId: 's_fill0001', stepNo: 1, stepCount: 4 };

function render(shot: Row, recipe: RunRowView | null = null): { phone: HTMLElement; wide: HTMLElement } {
	const phone = document.body.appendChild(document.createElement('div'));
	const wide = document.body.appendChild(document.createElement('div'));
	mounted.push(mount(PhoneShotRow, { target: phone, props: { shot, recipe, syncPip: 'local', syncTitle: '', onclick: () => {} } }));
	mounted.push(mount(ShotRow, { target: wide, props: { shot, recipe, onclick: () => {} } }));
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

it("a recipe's shot: its name and tags, the parts line, and the profile under them (#1224)", () => {
	const shot = row({ run: RUN, brewMethod: null, recipeName: null, profileName: 'Adaptive v2', bean: { name: 'Guji' }, summary: CURVE } as Partial<Row>);
	expect(render(shot).wide.querySelector('.is-mark')).toBeNull();
	const { phone, wide } = render(shot, {
		name: 'Double flat white',
		drinker: 'Sam',
		tags: [
			{ text: '1 of 3', warn: false },
			{ text: 'partial', warn: true }
		],
		parts: '+ milk 152 g · 33 s'
	});
	expect(phone.querySelector('.psr-name')?.textContent).toBe('Double flat white · Sam1 of 3partial');
	expect(phone.querySelector('.psr-parts')?.textContent).toBe('+ milk 152 g · 33 s');
	expect(phone.querySelector('.psr-bean')?.textContent).toBe('Guji · Adaptive v2');
	expect(wide.querySelector('.hi-row-name')?.textContent).toContain('Double flat white · Sam');
	expect(wide.querySelector('.hi-row-parts')?.textContent).toBe('+ milk 152 g · 33 s');
	expect(wide.querySelector('.hi-row-bean')?.textContent).toBe('Guji · Adaptive v2 · 7 s');
	expect(wide.querySelector('.warn')?.textContent).toBe('partial');
	// The recipe's icon in place of the curve, as drawn: this one has none of its own, so a cup.
	for (const r of [phone, wide]) expect(r.querySelector('.recipe-icon')?.getAttribute('data-icon')).toBe('plain');
	expect(wide.querySelector('.is-mark')).not.toBeNull();
	expect(phone.querySelector('.is-mark')).not.toBeNull();
});

it('a run with no shot says so, with its time in place of the figures', () => {
	const { phone, wide } = render(row({ run: RUN, runOnly: true, brewMethod: null, recipeName: 'Tea', metadata: {} } as Partial<Row>), {
		name: 'Tea',
		icon: 'tea',
		tags: [],
		parts: 'water 250 g at 85 °C · steep 3:00',
		note: 'A recipe run · no shot',
		time: '3 min 40 s'
	});
	for (const r of [phone, wide]) {
		expect(r.textContent).toContain('A recipe run · no shot');
		expect(r.querySelector('.recipe-icon')?.getAttribute('data-icon')).toBe('tea');
		expect(r.textContent).toContain('3 min 40 s');
		expect(r.textContent).not.toContain('—');
		expect(r.textContent).not.toMatch(/yield|ratio/);
	}
});

it("a narrow list leaves out a recipe's ratio, and no other row's", () => {
	const wide = (recipe: RunRowView | null, narrow: boolean): string => {
		const target = document.body.appendChild(document.createElement('div'));
		mounted.push(mount(ShotRow, { target, props: { shot: row({ run: RUN }), recipe, narrow, onclick: () => {} } }));
		flushSync();
		return target.textContent ?? '';
	};
	const recipe = { name: 'Flat white', tags: [] };
	expect(wide(recipe, true)).not.toContain('ratio');
	expect(wide(recipe, false)).toContain('ratio');
	expect(wide(null, true)).toContain('ratio');
});
