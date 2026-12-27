/** Devices › Scale › Containers (#670): the list and the add and edit sheet, over the real library and core. */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';

vi.mock('$app/navigation', () => ({ goto: vi.fn(), beforeNavigate: vi.fn(), afterNavigate: vi.fn() }));

import { initTestWasm } from '#lib/testing/test-init.js';
import { getBeanStore } from '#lib/bean/index.js';
import { ContainerShape, UsualScale } from '#lib/bean/container.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { NO_DOSE_SCALE } from '#lib/state/ui-state.svelte.js';
import type { CremaApp } from '#lib/state/index.js';
import ContainersCard from './ContainersCard.svelte';

Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

const library = getBeanStore();
let component: ReturnType<typeof mount> | null = null;

beforeAll(async () => {
	await initTestWasm();
});
beforeEach(() => {
	library.clearAll();
	getSettingsStore().reset();
	localStorage.clear();
});
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

function render(steadyG: number | null = null) {
	const app = {
		state: { current: { scaleState: steadyG === null ? 'idle' : 'ready', scaleName: 'Example scale', doseScale: NO_DOSE_SCALE } },
		steadyWeightG: () => steadyG
	} as unknown as CremaApp;
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(ContainersCard, { target, props: { app } });
	flushSync();
	const text = () => document.body.textContent?.replace(/\s+/g, ' ') ?? '';
	const click = (name: string) => {
		const b = [...document.querySelectorAll('button')].find((x) => (x.getAttribute('aria-label') ?? x.textContent?.trim()) === name);
		if (!b) throw new Error(`no button ${name}`);
		b.click();
		flushSync();
	};
	const field = (label: string) => {
		const l = [...document.querySelectorAll('label')].find((x) => x.textContent?.trim() === label)!;
		return document.getElementById(l.getAttribute('for')!) as HTMLInputElement;
	};
	const type = (label: string, value: string) => {
		const el = field(label);
		el.value = value;
		el.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
	};
	return { text, click, field, type };
}

describe('the Containers list and sheet', () => {
	it('adds one from the steady reading', () => {
		const p = render(226.04);
		p.click('Add container');
		expect(p.text()).toContain('226.0 g steady on Example scale. Put it on empty.');
		expect(p.field('Empty weight').value).toBe('226.0');
		p.type('Name', 'Example jug');
		p.click('Jug');
		p.click('Milk');
		p.type('Holds up to', '350');
		p.click('Save');
		expect(library.containers).toMatchObject([
			{ name: 'Example jug', shape: ContainerShape.Jug, usualScale: UsualScale.Cup, usualContents: 'milk', capacityG: 350 }
		]);
		expect(library.containers[0].emptyG).toBeCloseTo(226.04, 2);
		expect(p.text()).toContain('Containers · 1');
		expect(p.text()).toContain('cup scale · usually milk · holds 350 g');
	});

	it('a typed weight wins over the scale, and a dosing cup goes on the dose scale', () => {
		const p = render(226);
		p.click('Add container');
		p.type('Empty weight', '42,6');
		p.type('Name', 'Example dosing cup');
		p.click('Dosing cup');
		p.click('Save');
		expect(library.containers).toMatchObject([{ emptyG: expect.closeTo(42.6, 2), usualScale: UsualScale.Dose }]);
	});

	it('what can\'t be saved says why, and the sheet stays', () => {
		const p = render();
		p.click('Add container');
		p.click('Save');
		expect(p.text()).toContain('Give it a name.');
		p.type('Name', 'Example mug');
		p.click('Save');
		expect(p.text()).toContain('Enter its empty weight, more than 0 g.');
		expect(library.allContainers).toEqual([]);
	});

	it('a close weight warns, and saving is allowed', () => {
		library.addContainer({ name: 'Example mug', emptyG: 310, shape: ContainerShape.Mug });
		const p = render();
		p.click('Add container');
		p.type('Name', 'Example cup');
		p.type('Empty weight', '310.4');
		expect(p.text()).toContain('Close to Example mug: Crema may mix them up');
		p.click('Save');
		expect(library.containers).toHaveLength(2);
	});

	it('edit keeps the stored grams when only the name changes, in ounces too', () => {
		library.addContainer({ name: 'Example mug', emptyG: 310.2, capacityG: 333, shape: ContainerShape.Mug });
		getSettingsStore().set('weightUnit', 'oz');
		const p = render(226);
		p.click('Edit Example mug');
		expect(p.field('Empty weight').value).toBe('10.94');
		expect(p.text(), 'not close to itself').not.toContain('Close to');
		p.type('Name', 'Example big mug');
		p.click('Save');
		expect(library.containers).toMatchObject([{ name: 'Example big mug', capacityG: 333 }]);
		expect(library.containers[0].emptyG).toBeCloseTo(310.2, 3);
	});

	it.each([
		['Coffee', 'beverage', 'usually coffee'],
		['Beans', 'dose', 'usually beans']
	])('%s is stored as %s, and opens on its choice', (label, wire, says) => {
		library.addContainer({ name: 'Example mug', emptyG: 310, shape: ContainerShape.Mug });
		const p = render();
		p.click('Edit Example mug');
		const group = document.querySelector('[aria-label="Usually holds"]')!;
		expect([...group.querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Nothing set', 'Coffee', 'Beans', 'Milk', 'Water', 'Other…']);
		p.click(label);
		p.click('Save');
		expect(library.containers).toMatchObject([{ usualContents: wire }]);
		expect(p.text()).toContain(says);
		p.click('Edit Example mug');
		expect(document.querySelector('[aria-label="Usually holds"] [aria-pressed="true"]')?.textContent).toBe(label);
	});

	it('free text stays under Other as it is', () => {
		library.addContainer({ name: 'Example mug', emptyG: 310, shape: ContainerShape.Mug, usualContents: 'espresso' });
		const p = render();
		p.click('Edit Example mug');
		expect(document.querySelector('[aria-label="Usually holds"] [aria-pressed="true"]')?.textContent).toBe('Other…');
		expect(document.querySelector<HTMLInputElement>('[aria-label="What it usually holds"]')?.value).toBe('espresso');
	});

	it('delete is in Edit, and leaves a tombstone', () => {
		library.addContainer({ name: 'Example mug', emptyG: 310, shape: ContainerShape.Mug });
		const p = render();
		p.click('Edit Example mug');
		expect(p.text()).toContain("If it's on a scale now, it's cleared.");
		p.click('Delete');
		expect(library.containers).toEqual([]);
		expect(library.allContainers).toHaveLength(1);
		expect(p.text()).not.toContain('Example mug');
	});
});
