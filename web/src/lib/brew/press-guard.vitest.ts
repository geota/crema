/** What a press on Brew's buttons may do (recipe-brew-page.md §4). */
import { afterEach, beforeEach, expect, test } from 'vitest';
import { DOUBLE_TAP_MS, PressGuard, START_HOLD_MS, type Control } from './press-guard.js';

const next = (step: string): Control => ({ id: `next|${step}`, starts: false, hand: true });
const start: Control = { id: 'startMachine|shot', starts: true, hand: false };
const stop: Control = { id: 'stop|water', starts: false, hand: false };

let now = 0;
let guard: PressGuard;
let button: HTMLButtonElement;
beforeEach(() => {
	now = 10_000;
	guard = new PressGuard(() => now);
	button = document.body.appendChild(document.createElement('button'));
});
afterEach(() => button.remove());

const down = (c: Control) => guard.down(c, button);
const up = (target: Element = button) => target.dispatchEvent(new Event('pointerup', { bubbles: true }));
const click = (c: Control, detail = 1) => guard.take({ detail }, c);
/** A whole tap, as the browser sends it. */
const tap = (c: Control) => (down(c), up(), click(c));

test('Next, then Next: a double tap is one, a later tap is the next step’s', () => {
	guard.shows(next('a'));
	expect(tap(next('a'))).toBe(true);
	guard.shows(next('b'));
	now += DOUBLE_TAP_MS - 100;
	expect(tap(next('b'))).toBe(false);
	now += DOUBLE_TAP_MS;
	expect(tap(next('b'))).toBe(true);
});

test('a double tap on Next before a machine step starts nothing; a fresh press later does', () => {
	guard.shows(next('a'));
	expect(tap(next('a'))).toBe(true);
	guard.shows(start);
	now += 150;
	expect(tap(start)).toBe(false);
	now += START_HOLD_MS - 151;
	expect(tap(start)).toBe(false);
	now += 1;
	expect(tap(start)).toBe(true);
});

test('early taps on a Start don’t put it off again', () => {
	guard.shows(next('a'));
	guard.shows(start);
	for (let i = 0; i < 4; i++) {
		now += 240;
		expect(tap(start)).toBe(false);
	}
	now += 40;
	expect(tap(start)).toBe(true);
});

test('a finger held while Start appears: the hold counts from its release', () => {
	guard.shows(next('a'));
	down(next('a'));
	guard.shows(start);
	now += 5_000;
	up();
	expect(click(start), 'pressed on Next, released on Start').toBe(false);
	now += START_HOLD_MS - 1;
	expect(tap(start)).toBe(false);
	now += 1;
	expect(tap(start)).toBe(true);
});

test('Stop never waits, and holds while the step changes under it', () => {
	guard.shows(start);
	guard.shows(stop);
	expect(tap(stop)).toBe(true);
	down(stop);
	guard.shows(stop); // the same flow, another step
	up();
	expect(click(stop)).toBe(true);
	// Pressed on Next, released on Stop: another button.
	down(next('a'));
	guard.shows(stop);
	up();
	expect(click(stop)).toBe(false);
});

test('released or dragged off, or with no press of its own, a click does nothing', () => {
	guard.shows(next('a'));
	down(next('a'));
	up(document.body);
	expect(click(next('a'))).toBe(false);
	expect(click(next('a')), 'a pointer click never seen to begin').toBe(false);
	down(next('a'));
	window.dispatchEvent(new Event('pointercancel'));
	expect(click(next('a'))).toBe(false);
	// A keyboard's or a screen reader's click has no pointer.
	expect(click(next('a'), 0)).toBe(true);
});

test('a screen reader’s click waits out a new Start as a press does', () => {
	guard.shows(next('a'));
	guard.shows(start);
	expect(click(start, 0)).toBe(false);
	now += START_HOLD_MS;
	expect(click(start, 0)).toBe(true);
});

test('the focus leaving the last button never ends the press begun on this one', () => {
	const other = document.body.appendChild(document.createElement('button'));
	down(next('a'));
	// The browser blurs the old button after pointerdown on the new one.
	guard.blur({ currentTarget: other } as unknown as FocusEvent);
	up();
	expect(click(next('a'))).toBe(true);
	down(next('b'));
	guard.blur({ currentTarget: button } as unknown as FocusEvent);
	now += DOUBLE_TAP_MS;
	expect(click(next('b'))).toBe(false);
	other.remove();
});

test('a held key’s repeats press nothing, and Space acts on what it was pressed on', () => {
	const key = (init: KeyboardEventInit) => {
		const e = new KeyboardEvent('keydown', { ...init, cancelable: true });
		Object.defineProperty(e, 'currentTarget', { value: button });
		return e;
	};
	guard.shows(next('a'));
	const repeat = key({ key: 'Enter', repeat: true });
	guard.key(repeat, next('a'));
	expect(repeat.defaultPrevented).toBe(true);
	guard.key(key({ key: ' ' }), next('a'));
	expect(click(next('b'), 0)).toBe(false);
});
