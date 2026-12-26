/**
 * The countdown on the timer card and the phone's ready card (#1485): it moves
 * every second between the core's views, and only while it's on screen.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { TtrSource, TtrStatus, type TimeToReadyView } from '#lib/core/crema-core.js';
import TimeToReadyTimer from './TimeToReadyTimer.svelte';

let cmp: ReturnType<typeof mount> | null = null;
let hidden = false;

beforeEach(() => {
	vi.useFakeTimers({ now: 1_000_000 });
	hidden = false;
	vi.spyOn(document, 'hidden', 'get').mockImplementation(() => hidden);
});
afterEach(() => {
	if (cmp) void unmount(cmp);
	cmp = null;
	document.body.innerHTML = '';
	vi.restoreAllMocks();
	vi.useRealTimers();
});

const estimating = (secs: number, extra: Partial<TimeToReadyView> = {}): TimeToReadyView => ({
	status: TtrStatus.Estimating,
	secs,
	progress: 0.5,
	source: TtrSource.Live,
	priorRows: 0,
	headC: 70,
	targetC: 88,
	readyC: 78,
	...extra
});

function render(view: TimeToReadyView): { el: HTMLElement; props: { view: TimeToReadyView; fromWallMs: number; tempUnit: 'C' } } {
	const el = document.body.appendChild(document.createElement('div'));
	const props = $state({ view, fromWallMs: Date.now(), tempUnit: 'C' as const });
	cmp = mount(TimeToReadyTimer, { target: el, props });
	flushSync();
	return { el, props };
}

const value = (el: HTMLElement): string | undefined => el.querySelector('.crema-timer-val')?.textContent ?? undefined;

/** Time goes by; each timer's change is shown before the next is set. */
function pass(ms: number): void {
	for (let gone = 0; gone < ms; gone += 100) {
		vi.advanceTimersByTime(100);
		flushSync();
	}
}

describe('TimeToReadyTimer', () => {
	it('counts every second, with coarse words for a screen reader', () => {
		const { el } = render(estimating(130));
		expect(value(el)).toBe('2:10');
		const timer = el.querySelector('[role="timer"]');
		expect(timer?.getAttribute('aria-label')).toBe('Heating · ~2 min');
		for (let left = 129; left >= 121; left--) {
			pass(1_000);
			expect(value(el)).toBe(`2:0${left - 120}`);
			expect(timer?.getAttribute('aria-label')).toBe('Heating · ~2 min');
		}
		expect(el.querySelector('[aria-live]')).toBeNull();
	});

	it('goes on from a new view, at its rate', () => {
		const { el, props } = render(estimating(20));
		pass(2_300);
		expect(value(el)).toBe('0:18');
		Object.assign(props, { view: estimating(18, { countdownRate: 0.5 }), fromWallMs: Date.now() });
		flushSync();
		expect(value(el)).toBe('0:18');
		pass(1_900);
		expect(value(el)).toBe('0:18');
		pass(100);
		expect(value(el)).toBe('0:17');
	});

	it('ends in words, and the ticking with it', () => {
		const { el } = render(estimating(6));
		pass(1_000);
		expect(value(el)).toBe('0:05');
		pass(1_000);
		expect(value(el)).toBeUndefined();
		expect(el.querySelector('.crema-timer-step')?.textContent).toBe('Almost ready');
		expect(vi.getTimerCount()).toBe(0);
	});

	it('stops in a hidden tab and with the card gone, and is right when shown again', () => {
		const { el } = render(estimating(60));
		expect(vi.getTimerCount()).toBe(1);
		hidden = true;
		document.dispatchEvent(new Event('visibilitychange'));
		flushSync();
		expect(vi.getTimerCount()).toBe(0);
		pass(25_000);
		hidden = false;
		document.dispatchEvent(new Event('visibilitychange'));
		flushSync();
		expect(value(el)).toBe('0:35');
		expect(vi.getTimerCount()).toBe(1);
		if (cmp) void unmount(cmp);
		cmp = null;
		flushSync();
		expect(vi.getTimerCount()).toBe(0);
	});

	it('after Ready says how long it took, or that the group is still warming (#1486)', () => {
		const ready: TimeToReadyView = { status: TtrStatus.Ready, warmedUpInS: 33, priorRows: 0, headC: 77.7, targetC: 88 };
		const { el, props } = render({ ...ready, stillWarming: true });
		const line = (): string | null | undefined => el.querySelector('.ttr-warmed')?.textContent;
		expect(line()).toBe('Group still warming · 78° → 88°');
		expect(el.querySelector('.crema-timer-step')?.textContent).toBe('Ready');
		expect(value(el)).toBeUndefined();
		Object.assign(props, { view: { ...ready, stillWarming: true, headC: 79, targetC: 92 } });
		flushSync();
		expect(line()).toBe('Group still warming · 79° → 92°');
		Object.assign(props, { view: ready });
		flushSync();
		expect(line()).toBe('Warmed up in 0:33');
		expect(vi.getTimerCount()).toBe(0);
	});

	it('shows the temperatures while there is no estimate', () => {
		const { el } = render({ status: TtrStatus.NoEstimate, priorRows: 0, headC: 72, targetC: 88 });
		expect(value(el)).toBe('72° → 88°');
		expect(vi.getTimerCount()).toBe(0);
	});
});
