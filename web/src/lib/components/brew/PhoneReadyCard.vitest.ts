/**
 * The phone ready card's time to ready (#671): while the DE1 heats after a
 * wake, the badge reads the core's phone line with a warm-up bar; "Heating…"
 * with no view; "Warmed up in m:ss" after Ready.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount, type ComponentProps } from 'svelte';
import { TtrSource, TtrStatus, type TimeToReadyView } from '#lib/core/crema-core.js';
import PhoneReadyCard from './PhoneReadyCard.svelte';

// The plan curve's uPlot reads matchMedia when it loads; jsdom has none.
vi.hoisted(() => {
	window.matchMedia ??= ((query: string) => ({
		matches: false,
		media: query,
		onchange: null,
		addListener: () => undefined,
		removeListener: () => undefined,
		addEventListener: () => undefined,
		removeEventListener: () => undefined,
		dispatchEvent: () => false
	})) as typeof window.matchMedia;
});

let cmp: ReturnType<typeof mount> | null = null;
afterEach(() => {
	if (cmp) unmount(cmp);
	cmp = null;
	document.body.innerHTML = '';
});

const base: ComponentProps<typeof PhoneReadyCard> = {
	readiness: 'heating',
	group: 'Group 72.4 °C',
	dose: { value: '18.0', unit: 'g' },
	yieldOut: { value: '36.0', unit: 'g' },
	ratio: '1:2.0',
	segments: undefined,
	preinf: undefined,
	temp: { value: '93.0', unit: '°C' },
	preinfSeconds: 8,
	pressure: null,
	estTime: null
};

function render(view: TimeToReadyView | null, readiness = base.readiness): HTMLElement {
	const target = document.createElement('div');
	document.body.appendChild(target);
	cmp = mount(PhoneReadyCard, {
		target,
		props: { ...base, readiness, ttr: view, ttrFromWallMs: Date.now() }
	});
	flushSync();
	return target;
}

const badge = (el: HTMLElement): string => el.querySelector('.pready-badge')?.textContent?.trim() ?? '';

describe('PhoneReadyCard time to ready', () => {
	it('no view yet: plain Heating, no bar', () => {
		const el = render(null);
		expect(badge(el)).toBe('Heating…');
		expect(el.querySelector('[role="progressbar"]')).toBeNull();
	});

	it('estimating: the phone line and the bar', () => {
		const el = render({
			status: TtrStatus.Estimating,
			secs: 105,
			progress: 0.5,
			source: TtrSource.Live,
			priorRows: 0,
			headC: 80,
			targetC: 88
		});
		expect(badge(el)).toBe('Heating · ready in 1:45');
		expect(el.querySelector('[role="progressbar"]')?.getAttribute('aria-valuenow')).toBe('50');
	});

	it('counts down between the core\'s views, with coarse words for a screen reader', () => {
		vi.useFakeTimers({ now: 1_000_000 });
		try {
			const el = render({ status: TtrStatus.Estimating, secs: 105, progress: 0.5, priorRows: 0 });
			for (let s = 0; s < 3; s++) {
				vi.advanceTimersByTime(1_000);
				flushSync();
			}
			expect(badge(el)).toBe('Heating · ready in 1:42');
			expect(el.querySelector('[role="timer"]')?.getAttribute('aria-label')).toBe('Heating · 1:45');
		} finally {
			vi.useRealTimers();
		}
	});

	it('almost ready', () => {
		const el = render({ status: TtrStatus.AlmostReady, secs: 9, progress: 0.97, priorRows: 0 });
		expect(badge(el)).toBe('Almost ready');
		expect(el.querySelector('[role="progressbar"]')).not.toBeNull();
	});

	it('no estimate: Heating, no bar', () => {
		const el = render({ status: TtrStatus.NoEstimate, priorRows: 0, headC: 72, targetC: 88 });
		expect(badge(el)).toBe('Heating');
		expect(el.querySelector('[role="progressbar"]')).toBeNull();
	});

	it('ready: Ready to brew and how long it took', () => {
		const el = render({ status: TtrStatus.Ready, warmedUpInS: 93, priorRows: 0 }, 'ready');
		expect(badge(el)).toBe('Ready to brew');
		expect(el.querySelector('.pready-warmed')?.textContent).toBe('Warmed up in 1:33');
	});

	it('ready with the group still warming: the badge stays Ready to brew (#1486)', () => {
		const view = { status: TtrStatus.Ready, warmedUpInS: 93, stillWarming: true, headC: 77.7, targetC: 88, priorRows: 0 };
		const el = render(view, 'ready');
		expect(badge(el)).toBe('Ready to brew');
		expect(el.querySelector('.pready-warmed')?.textContent).toBe('Group still warming · 78° → 88°');
	});
});

describe('the dose scale on the ready card (#666)', () => {
	function renderDose(doseFollow: ComponentProps<typeof PhoneReadyCard>['doseFollow']): HTMLElement {
		const target = document.body.appendChild(document.createElement('div'));
		cmp = mount(PhoneReadyCard, { target, props: { ...base, doseFollow } });
		flushSync();
		return target;
	}

	it('weighing: the dose stays put and the line carries the live weight (as Android)', () => {
		const t = renderDose({ badge: null, line: 'weighing… · 14.2 g · holds when steady' });
		expect(t.querySelector('.pready-num')!.textContent).toContain('18.0');
		expect(t.querySelector('[data-testid="ready-dose-line"]')!.textContent).toBe(
			'weighing… · 14.2 g · holds when steady'
		);
	});

	it("weighed: the dose with its tag; none: today's card", () => {
		const t = renderDose({ badge: 'Weighed', line: 'Skale II · 7:38 · ratio 1:2.0' });
		expect(t.querySelector('.pready-num')!.textContent).toContain('18.0');
		expect(t.querySelector('.pready-dose')!.textContent.replace(/\s+/g, ' ').trim()).toBe('Weighed Skale II · 7:38 · ratio 1:2.0');
		// Beside the dose it pushed the ratio off a 390 px phone.
		expect(t.querySelector('.pready-target .pready-tag')).toBeNull();
		if (cmp) unmount(cmp);
		document.body.innerHTML = '';
		const plain = renderDose(null);
		expect(plain.querySelector('.pready-tag')).toBeNull();
		expect(plain.querySelector('[data-testid="ready-dose-line"]')).toBeNull();
	});
});
